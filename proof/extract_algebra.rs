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

/// Saturating difference: `a - b` when `a > b`, otherwise 0 (the RFC 9111 4.2 clamp of a
/// lifetime that has already passed).
#[inline]
pub fn cache_sat_sub(a: u64, b: u64) -> u64 {
    if a > b {
        a - b
    } else {
        0
    }
}

/// The larger of two words.
#[inline]
pub fn cache_max_u64(a: u64, b: u64) -> u64 {
    if a >= b {
        a
    } else {
        b
    }
}

/// `now + f`, saturated at u64::MAX. The room `u64::MAX - now` never underflows.
#[inline]
pub fn cache_clamp_add(now: u64, f: u64) -> u64 {
    if f <= 18446744073709551615 - now {
        now + f
    } else {
        18446744073709551615
    }
}

/// Apparent age from the `Date` header (`src/http_cache/policy.rs`): `now - date` when the
/// header is present and the clock is not behind it, otherwise 0.
#[inline]
pub fn cache_apparent_age(now_ms: u64, has_date: bool, date_ms: u64) -> u64 {
    if has_date {
        if now_ms >= date_ms {
            now_ms - date_ms
        } else {
            0
        }
    } else {
        0
    }
}

/// Expiry instant (`src/http_cache/policy.rs::cache_expires_at_unix_ms`). Returns
/// `(has_expiry, expires_at_ms)`. The lifetime is `max-age` when present, otherwise
/// `Expires` minus the `Date` (minus the receipt time when there is no `Date`), saturating
/// at 0. The response age is the larger of the apparent age and the `Age` header; it is
/// subtracted from the lifetime, and the expiry saturates at u64::MAX.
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
    let apparent_age_ms = cache_apparent_age(now_ms, has_date, date_ms);
    let response_age_ms = cache_max_u64(apparent_age_ms, age_ms);
    let base_ms = if has_date { date_ms } else { now_ms };
    let lifetime_ms = if has_max_age {
        max_age_ms
    } else {
        cache_sat_sub(expires_ms, base_ms)
    };
    if has_max_age || has_expires {
        let freshness_ms = cache_sat_sub(lifetime_ms, response_age_ms);
        (true, cache_clamp_add(now_ms, freshness_ms))
    } else {
        (false, 0)
    }
}

/// Gregorian leap-year rule (`src/http_cache/date.rs`, RFC 9110 5.6.7 calendar).
#[inline]
pub fn is_leap_year(year: u32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Days in `month` of `year`; 0 when `month` names no month.
#[inline]
pub fn days_in_month(year: u32, month: u32) -> u32 {
    if month == 2 {
        if is_leap_year(year) {
            29
        } else {
            28
        }
    } else if month == 4 || month == 6 || month == 9 || month == 11 {
        30
    } else if month >= 1 && month <= 12 {
        31
    } else {
        0
    }
}

/// Days of `year` before the first day of `month`.
#[inline]
pub fn days_before_month(year: u32, month: u32) -> u32 {
    let leap = if is_leap_year(year) { 1 } else { 0 };
    if month == 1 {
        0
    } else if month == 2 {
        31
    } else if month == 3 {
        59 + leap
    } else if month == 4 {
        90 + leap
    } else if month == 5 {
        120 + leap
    } else if month == 6 {
        151 + leap
    } else if month == 7 {
        181 + leap
    } else if month == 8 {
        212 + leap
    } else if month == 9 {
        243 + leap
    } else if month == 10 {
        273 + leap
    } else if month == 11 {
        304 + leap
    } else if month == 12 {
        334 + leap
    } else {
        0
    }
}

/// Days from 1970-01-01 to 1 January of `year`, in closed form (the leap-year count
/// `p/4 - p/100 + p/400` over `p = year - 1`, shifted by the 477 days that cancel the
/// 1969 count). Zero for `year <= 1970`.
#[inline]
pub fn days_before_year(year: u32) -> u64 {
    if year <= 1970 {
        0
    } else {
        let y = year as u64;
        let p = y - 1;
        365 * (y - 1970) + p / 4 - p / 100 + p / 400 - 477
    }
}

/// Days from 1970-01-01 to the given civil date. `(false, 0)` when the date is not a real
/// day in 1970 to 9999.
#[inline]
pub fn days_from_civil(year: u32, month: u32, day: u32) -> (bool, u64) {
    if year < 1970
        || year > 9999
        || month < 1
        || month > 12
        || day < 1
        || day > days_in_month(year, month)
    {
        (false, 0)
    } else {
        (
            true,
            days_before_year(year) + days_before_month(year, month) as u64 + (day as u64 - 1),
        )
    }
}

/// Unix milliseconds of an HTTP-date's fields (`src/http_cache/date.rs::unix_ms_from_fields`).
/// `(false, 0)` when the calendar fields or the time of day (leap second 60 allowed) are
/// not valid, or when the date is before 1970.
#[inline]
pub fn http_date_ms(
    year: u32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> (bool, u64) {
    let (valid, days) = days_from_civil(year, month, day);
    if !valid || hour > 23 || minute > 59 || second > 60 {
        (false, 0)
    } else {
        (
            true,
            (days * 86_400 + hour as u64 * 3_600 + minute as u64 * 60 + second as u64) * 1_000,
        )
    }
}

/// RFC 9110 5.6.7 two-digit year of an RFC 850 date (`src/http_cache/date.rs::rfc850_year`).
/// The resolved year is the most recent year with those last two digits that is not more
/// than 50 years after `now_year`. `now_year` must be the civil year containing `now_days`
/// (days since 1970-01-01), which the kernel checks; otherwise `(false, 0)`.
#[inline]
pub fn rfc850_year(two_digits: u32, now_year: u32, now_days: u64) -> (bool, u32) {
    if two_digits > 99 || now_year < 1970 || now_year > 9999 {
        (false, 0)
    } else {
        let start = days_before_year(now_year);
        let length: u64 = if is_leap_year(now_year) { 366 } else { 365 };
        if now_days < start || now_days - start >= length {
            (false, 0)
        } else {
            let top = now_year + 50;
            let base = top - top % 100;
            if two_digits <= top % 100 {
                (true, base + two_digits)
            } else {
                (true, base + two_digits - 100)
            }
        }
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

/// Outcome of one proxied robots.txt transfer (`src/fetch.rs::proxy_fetch`). `complete` is
/// whether curl exited 0; `http_code` is the parsed `%{http_code}`, or 0 when it is missing or
/// does not parse. Returns 0 = a response with that status (RFC 9110 15: a three-digit code
/// 100 to 599, from a complete transfer), 1 = no definitive answer. A `407` is the proxy's own
/// (RFC 9110 15.5.8), so it is no answer from the origin.
#[inline]
pub fn proxy_transfer_outcome(complete: bool, http_code: u32) -> u8 {
    if complete && http_code >= 100 && http_code <= 599 && http_code != 407 {
        0
    } else {
        1
    }
}

/// Whether a robots verdict lets a request through (`src/fetch/native/robots_policy.rs`).
/// `verdict` uses the `robots_verdict` encoding: 0 = rules, 1 = allow all, 2 and above =
/// disallow all. `rules_allow` is the parsed rules' answer for the target (true when the URL
/// has no robots target), and is ignored unless the verdict is 0.
#[inline]
pub fn robots_permits(verdict: u8, rules_allow: bool) -> bool {
    if verdict == 0 {
        rules_allow
    } else if verdict == 1 {
        true
    } else {
        false
    }
}

/// WebMCP control eligibility (`src/webmcp/schema.rs::parameter_controls`). `kind` is the
/// `ControlKind` code: 0 to 7 are supported kinds, 8 and up are unsupported. `disabled` is
/// HTML "actually disabled", including a disabled fieldset ancestor. `readonly` excludes a
/// control only where `readonly` takes effect, which is the text-like and textarea kinds (0, 1).
#[inline]
pub fn webmcp_control_eligible(kind: u8, disabled: bool, readonly: bool) -> bool {
    if kind >= 8 || disabled {
        false
    } else if readonly && kind <= 1 {
        false
    } else {
        true
    }
}

/// Whether `required` takes effect on a control of this kind (`schema.rs::input_schema`):
/// the text-like, textarea, select, checkbox and radio kinds (0 to 4).
#[inline]
pub fn webmcp_required_applies(kind: u8) -> bool {
    kind <= 4
}

/// A supplied argument is accepted when its parameter exists and the parameter allows its
/// shape (`src/webmcp/plan.rs::prepare_fill`, once per input member).
#[inline]
pub fn webmcp_entry_accept(known: bool, value_ok: bool) -> bool {
    known && value_ok
}

/// Choice rule (`src/webmcp/plan.rs::prepare_fill`). `count` values were given,
/// `distinct` of them are distinct and `offered_hits` of them are members of the enabled
/// choices. A multiple choice needs no repeats (`webmcp_values_unique`) and every value
/// offered; a single choice needs exactly one value, offered.
#[inline]
pub fn webmcp_choice_accept(multiple: bool, count: u64, distinct: u64, offered_hits: u64) -> bool {
    if multiple {
        webmcp_values_unique(count, distinct) && offered_hits == count
    } else {
        count == 1 && offered_hits == 1
    }
}

/// Whether a parameter's control, after the planned update, is suffering from being missing
/// (`src/webmcp/tools.rs::prepare_call`). `shape` is the parameter shape code: 0 text, 1 flag,
/// 2 single select, 3 radio, 4 multiple select, 5 checkbox group; other codes are missing.
#[inline]
pub fn webmcp_value_missing(
    shape: u8,
    empty: bool,
    checked: bool,
    placeholder: bool,
    unmet: u64,
) -> bool {
    if shape == 0 {
        empty
    } else if shape == 1 {
        if checked {
            false
        } else {
            true
        }
    } else if shape == 2 {
        if placeholder {
            empty
        } else {
            false
        }
    } else if shape == 3 {
        if checked {
            false
        } else {
            true
        }
    } else if shape == 4 {
        empty
    } else if shape == 5 {
        unmet != 0
    } else {
        true
    }
}

/// Required-parameter rule (`src/webmcp/tools.rs::prepare_call`, once per parameter).
#[inline]
pub fn webmcp_required_met(required: bool, present: bool, missing: bool) -> bool {
    if required {
        if present {
            if missing {
                false
            } else {
                true
            }
        } else {
            false
        }
    } else {
        true
    }
}

/// Submission gate (`src/webmcp/execute.rs::invoke_declarative`). A form submits when it has
/// `novalidate` or no enabled control in it is suffering from being missing.
#[inline]
pub fn webmcp_submit_allowed(no_validate: bool, missing_required: u64) -> bool {
    no_validate || missing_required == 0
}

/// Chromium cookie layout (`src/cookie_import/chrome.rs` `split_prefix`): the tag of an
/// `encrypted_value`. `len` is the column length; `b0`, `b1`, `b2` are its first three octets
/// (`0` past the end). Codes: 0 plain (empty column), 1 `v10`, 2 `v11`, 3 `v20`, 4 unknown.
#[inline]
pub fn cookie_layout(len: u64, b0: u8, b1: u8, b2: u8) -> u8 {
    if len == 0 {
        0
    } else if len < 3 {
        4
    } else if b0 != 118 {
        4
    } else if b1 == 49 {
        if b2 == 48 {
            1
        } else if b2 == 49 {
            2
        } else {
            4
        }
    } else if b1 == 50 {
        if b2 == 48 {
            3
        } else {
            4
        }
    } else {
        4
    }
}

/// Cookie value route (`src/cookie_import/chrome.rs` `CookieDecryptor::decrypt`). `value_empty`
/// is whether the row's `value` column is empty; `layout` is a [`cookie_layout`] code and
/// `material` the key material in hand (0 none, 1 raw AES-256-GCM key, 2 Linux CBC keys,
/// 3 macOS CBC keys). Routes: 0 `value` column, 1 CBC peanuts, 2 CBC Secret Service,
/// 3 CBC Keychain, 4 AES-256-GCM, 5 reject.
#[inline]
pub fn cookie_route(value_empty: bool, layout: u8, material: u8) -> u8 {
    if layout == 0 {
        0
    } else if layout > 3 {
        5
    } else if !value_empty {
        5
    } else if layout == 1 {
        if material == 1 {
            4
        } else if material == 2 {
            1
        } else if material == 3 {
            3
        } else {
            5
        }
    } else if layout == 2 {
        if material == 2 {
            2
        } else {
            5
        }
    } else if layout == 3 {
        if material == 1 {
            4
        } else {
            5
        }
    } else {
        5
    }
}

/// PKCS#7 body length (`src/cookie_import/crypto.rs` `chromium_cbc_decrypt`). `len` is the
/// decrypted length, `last` its last octet (`0` when empty) and `run` the number of trailing
/// octets equal to `last`. Returns `(true, n)` with the body length `n` when the padding is
/// valid, else `(false, 0)`.
#[inline]
pub fn cookie_pkcs7_body_len(len: u64, last: u8, run: u64) -> (bool, u64) {
    let pad = last as u64;
    if len > 0 && len % 16 == 0 && last >= 1 && last <= 16 && pad <= len && pad <= run {
        (true, len - pad)
    } else {
        (false, 0)
    }
}

/// Host digest removal (`src/cookie_import/chrome.rs` `strip_host_digest`). `version_known`
/// and `version` are the store's `meta` version (`version` ignored when unknown); `len` is the
/// plaintext length and `digest_match` whether it starts with SHA-256(host_key). Returns
/// `(true, k)` with the number `k` of leading octets to remove, else `(false, 0)`.
#[inline]
pub fn cookie_digest_strip(
    version_known: bool,
    version: u64,
    len: u64,
    digest_match: bool,
) -> (bool, u64) {
    if !version_known {
        (false, 0)
    } else if version < 24 {
        (true, 0)
    } else if len >= 32 && digest_match {
        (true, 32)
    } else {
        (false, 0)
    }
}

/// One parsed page range is well formed (`MoliSpec.PrintPdf.rangeOk`): it starts at page 1 or
/// later and does not end before it starts (`src/cdp/dispatch.rs` `from_params`).
#[inline]
pub fn pdf_range_ok(first: u32, last: u32) -> bool {
    first >= 1 && first <= last
}

/// One range's step in deciding whether `page` is printed (`MoliSpec.PrintPdf.selectStep`):
/// once named, a page stays named (`src/pdf_out.rs` `select_pages`).
#[inline]
pub fn pdf_range_step(acc: bool, first: u32, last: u32, page: u32) -> bool {
    acc || (first <= page && page <= last)
}

/// Outcome of the page selection (`MoliSpec.PrintPdf.outcomeFields`): `1` syntax error,
/// `2` no page of the document is named, `0` print the `selected` pages.
#[inline]
pub fn pdf_select_outcome(ranges_ok: bool, selected: u32) -> u8 {
    if !ranges_ok {
        1
    } else if selected == 0 {
        2
    } else {
        0
    }
}

/// `scale`, in millionths, is within `[0.1, 2]` (`MoliSpec.PrintPdf.scaleOk`).
#[inline]
pub fn pdf_scale_ok(scale: u64) -> bool {
    scale >= 100_000 && scale <= 2_000_000
}

/// The sheet as printed (`MoliSpec.PrintPdf.orient`): landscape swaps width and height.
#[inline]
pub fn pdf_orient(landscape: bool, width: u64, height: u64) -> (u64, u64) {
    if landscape {
        (height, width)
    } else {
        (width, height)
    }
}

/// The content extent of one axis (`MoliSpec.PrintPdf.contentFields`): `(true, side - (a + b))`
/// when the margins leave room, else `(false, 0)`. Written as `a < side && b < side - a`, which
/// is `a + b < side` without forming the sum, so nothing overflows.
#[inline]
pub fn pdf_content_extent(side: u64, a: u64, b: u64) -> (bool, u64) {
    if a < side && b < side - a {
        (true, side - a - b)
    } else {
        (false, 0)
    }
}

/// Micro-inches to micro-points (`MoliSpec.PrintPdf.pointsFields`): a micro-inch is 72
/// micro-points. `(false, 0)` when the result does not fit in 64 bits, that is when
/// `micro_in * 72 >= 2^64`, i.e. `micro_in > 256204778801521550 = (2^64 - 1) / 72`.
#[inline]
pub fn pdf_points(micro_in: u64) -> (bool, u64) {
    if micro_in <= 256_204_778_801_521_550 {
        (true, micro_in * 72)
    } else {
        (false, 0)
    }
}

/// Flex base-size clamp (`MoliSpec.Flex.clampSize`, CSS 2.1 10.4): `value` limited by the
/// optional maximum `hi`, then raised to `lo`; the minimum wins when the bounds cross. Also
/// the step 3 hypothetical size (9.2) and the step 5d clamp (9.7).
#[inline]
pub fn flex_clamp(value: u64, lo: u64, has_hi: bool, hi: u64) -> u64 {
    let capped = if has_hi && value > hi { hi } else { value };
    if lo > capped {
        lo
    } else {
        capped
    }
}

/// Automatic minimum size (`MoliSpec.Flex.autoMin`, CSS Flexbox 4.5): zero for a scroll
/// container; otherwise the content size, no larger than the specified size when there is one,
/// and in all cases no larger than a definite maximum.
#[inline]
pub fn flex_auto_min(
    content: u64,
    has_spec: bool,
    spec: u64,
    has_max: bool,
    max: u64,
    scroll: bool,
) -> u64 {
    if scroll {
        0
    } else {
        let sized = if has_spec && content > spec {
            spec
        } else {
            content
        };
        if has_max && sized > max {
            max
        } else {
            sized
        }
    }
}

/// Inflexible item (`MoliSpec.Flex.inflexible`, CSS Flexbox 9.7 step 3): a zero flex factor, or
/// growing with a base size above the hypothetical size, or shrinking with one below it.
#[inline]
pub fn flex_inflexible(grow: bool, factor: u32, base: u64, hypo: u64) -> bool {
    if factor == 0 {
        true
    } else if grow {
        hypo < base
    } else {
        base < hypo
    }
}

/// Free space of a line (`MoliSpec.Flex.freeFields`): `(used < cap, |cap - used|)`, the
/// magnitude saturated at `u32::MAX`. The flag is the grow mode of step 1.
#[inline]
pub fn flex_free(cap: u64, used: u64) -> (bool, u32) {
    let d = if cap >= used { cap - used } else { used - cap };
    let m = if d <= 4294967295 {
        d as u32
    } else {
        4294967295
    };
    (used < cap, m)
}

/// Step 5b (`MoliSpec.Flex.limitFree`): when the unfrozen flex factors sum to less than one
/// (`factor_sum` in millionths), the initial free space scaled by that sum, rounded down, if it
/// is smaller than the remaining free space `rem`; otherwise `rem`.
#[inline]
pub fn flex_limit_free(rem: u32, initial: u32, factor_sum: u64) -> u32 {
    if factor_sum < 1_000_000 {
        let v = (initial as u64) * factor_sum / 1_000_000;
        if v < rem as u64 {
            v as u32
        } else {
            rem
        }
    } else {
        rem
    }
}

/// Distribution weight of an item (`MoliSpec.Flex.rawWeight`, step 5c): its flex grow factor
/// when growing; when shrinking, its flex shrink factor times its base size, in units, rounded
/// down. Factors are millionths.
#[inline]
pub fn flex_raw_weight(grow: bool, factor: u32, base: u32) -> u64 {
    if grow {
        factor as u64
    } else {
        (factor as u64) * (base as u64) / 1_000_000
    }
}

/// One weight divided by the divisor of the round's weight total (`MoliSpec.Flex.reduceFields`).
/// `(false, 0)` when the weight is not part of the total; the quotient always fits `u32`.
#[inline]
pub fn flex_reduce(weight: u64, total: u64) -> (bool, u32) {
    if weight <= total {
        let d = if total <= 4294967295 {
            1
        } else {
            total / 4294967296 + 1
        };
        (true, (weight / d) as u32)
    } else {
        (false, 0)
    }
}

/// Cumulative-rounded share of the free space (`MoliSpec.Flex.shareFields`): the item whose
/// weight `weight` follows cumulative weight `before` in a round of total `total` receives
/// `pre(before + weight) - pre(before)`, with `pre(P) = (free * P + total / 2) / total`.
/// `(false, 0)` when `before + weight` exceeds the total.
#[inline]
pub fn flex_share(free: u32, before: u32, weight: u32, total: u32) -> (bool, u32) {
    let r = free as u64;
    let p = before as u64;
    let w = weight as u64;
    let t = total as u64;
    if p + w <= t {
        // A zero total forces `p + w = 0`, so the divisor `1` leaves both parts at zero.
        let d = if t == 0 { 1 } else { t };
        let hi = (r * (p + w) + t / 2) / d;
        let lo = (r * p + t / 2) / d;
        (true, (hi - lo) as u32)
    } else {
        (false, 0)
    }
}

/// Target and violations of one unfrozen item (`MoliSpec.Flex.targetFields`, steps 5c and 5d).
/// Growing, the target is the clamped `base + share`; shrinking, the clamped `base - share`
/// (saturating at zero, so a negative target is floored at the min size). Returns
/// `(target, min violation, max violation)`.
#[inline]
pub fn flex_target(
    grow: bool,
    base: u64,
    share: u64,
    lo: u64,
    has_hi: bool,
    hi: u64,
) -> (u64, u64, u64) {
    if grow {
        let sum = base + share;
        let c = flex_clamp(sum, lo, has_hi, hi);
        // The saturating differences `c - sum` and `sum - c` both use `min(c, sum)`.
        let m = if c > sum { sum } else { c };
        (c, c - m, sum - m)
    } else {
        // `base - share` saturates at zero: subtract the smaller of the two.
        let s = if share < base { share } else { base };
        let c = flex_clamp(base - s, lo, has_hi, hi);
        let ca = c + share;
        let m = if ca > base { base } else { ca };
        (c, ca - m, base - m)
    }
}

/// Step 5e freeze rule (`MoliSpec.Flex.freezeRule`) for one unfrozen item, given the round's
/// total min violation `sum_min` and max violation `sum_max`: a zero total freezes every item,
/// a positive total the items with a min violation, a negative total those with a max one.
#[inline]
pub fn flex_freeze(sum_min: u64, sum_max: u64, vmin: u64, vmax: u64) -> bool {
    if sum_min == sum_max {
        true
    } else if sum_max < sum_min {
        vmin > 0
    } else {
        vmax > 0
    }
}

/// Pixel of a unit edge (`MoliSpec.Flex.pxSnap`): `units` rounded to the nearest pixel of
/// 64 units, halves up.
#[inline]
pub fn flex_px(units: u64) -> u64 {
    (units + 32) / 64
}

/// Text (UAX #9 rule L2) highest-level scan step (`MoliSpec.Text.maxStep`): the larger of the
/// running maximum and the next level. Production folds it over a line's kept levels.
#[inline]
pub fn bidi_level_max(acc: u8, level: u8) -> u8 {
    if level <= acc {
        acc
    } else {
        level
    }
}

/// Text (UAX #9 rule L2) lowest-level scan step (`MoliSpec.Text.minStep`).
#[inline]
pub fn bidi_level_min(acc: u8, level: u8) -> u8 {
    if acc <= level {
        acc
    } else {
        level
    }
}

/// Lowest odd level at or above the line's minimum (`MoliSpec.Text.lowestOdd`). An even
/// minimum is at most 254, so the checked addition never overflows.
#[inline]
pub fn bidi_lowest_odd(min_level: u8) -> u8 {
    if min_level % 2 == 1 {
        min_level
    } else {
        min_level + 1
    }
}

/// Whether pass `pass` of rule L2 runs on a line whose lowest odd level is `lowest_odd`
/// (`MoliSpec.Text.passRuns`): the passes run from the highest level down to that level.
#[inline]
pub fn bidi_pass_runs(lowest_odd: u8, pass: u8) -> bool {
    lowest_odd <= pass
}

/// Whether pass `pass` reverses an entry at `level` (`MoliSpec.Text.inPass`): rule L2 reverses
/// every run at that level or higher.
#[inline]
pub fn bidi_in_pass(pass: u8, level: u8) -> bool {
    pass <= level
}

/// Right-to-left level (`MoliSpec.Text.isRtl`): odd levels. A line with no such level is
/// drawn in logical order (rule L2 is the identity there).
#[inline]
pub fn bidi_is_rtl(level: u8) -> bool {
    level % 2 == 1
}

/// Whether a `white-space` value wraps lines (`MoliSpec.Text.WhiteSpace.wraps`, CSS Text 3
/// section 3). Codes: 0 normal, 1 pre, 2 nowrap, 3 pre-wrap, 4 pre-line, 5 break-spaces; any
/// other code is the initial value, normal. Only `pre` and `nowrap` do not wrap.
#[inline]
pub fn ws_wraps(ws: u8) -> bool {
    ws != 1 && ws != 2
}

/// Whether spaces and tabs collapse under a `white-space` value (`WhiteSpace.collapses`). Only
/// `pre`, `pre-wrap` and `break-spaces` preserve them; an unknown code is normal.
#[inline]
pub fn ws_collapses(ws: u8) -> bool {
    ws != 1 && ws != 3 && ws != 5
}

/// Whether a preserved space at the end of a line hangs (`WhiteSpace.endSpacesHang`). Only
/// `break-spaces` keeps them as content that wraps.
#[inline]
pub fn ws_end_spaces_hang(ws: u8) -> bool {
    ws != 5
}

/// Document white space (`MoliSpec.Text.docWhiteSpace`, CSS Text 3 section 4): U+0020 space,
/// U+0009 tab, U+000A and U+000D segment breaks. Non-breaking and other Unicode spaces are not
/// white space here.
#[inline]
pub fn css_doc_white_space(c: u32) -> bool {
    c == 0x20 || c == 0x09 || c == 0x0A || c == 0x0D
}

/// Soft wrap opportunity (`MoliSpec.Text.softWrap`): UAX #14 allows a break here, and the
/// `white-space` value governing the point wraps lines (CSS Text 3 section 5.1).
#[inline]
pub fn soft_wrap(ws: u8, uax14: bool) -> bool {
    ws_wraps(ws) && uax14
}

/// One step of the right-to-left scan of a line segment (`MoliSpec.Text.segStepSat`, widths
/// saturated at `u64::MAX`). `rest` is the content width of the atoms after this one in the
/// segment and whether any of them does not hang. A hanging atom with nothing after it in the
/// segment takes no room.
#[inline]
pub fn line_seg_step(w: u64, hang: bool, rest_w: u64, rest_seen: bool) -> (u64, bool) {
    if rest_seen {
        if w <= 18446744073709551615 - rest_w {
            (w + rest_w, true)
        } else {
            (18446744073709551615, true)
        }
    } else if hang {
        (0, false)
    } else {
        (w, true)
    }
}

/// The break decision before an atom (`MoliSpec.Text.breakBefore`, exact): break when the line
/// already holds something, the atom starts a segment (`opportunity`), and the segment does not
/// fit in the room left on the line. An overflowing sum is larger than any `avail`, so it breaks.
#[inline]
pub fn line_break_before(
    line_empty: bool,
    opportunity: bool,
    line_w: u64,
    seg_w: u64,
    avail: u64,
) -> bool {
    if line_empty || !opportunity {
        false
    } else if line_w <= 18446744073709551615 - seg_w {
        avail < line_w + seg_w
    } else {
        true
    }
}

/// The line width after an atom (`MoliSpec.Text.advance`, saturated at `u64::MAX`): a break
/// restarts the line at zero, then the atom's advance is added.
#[inline]
pub fn line_advance(broke: bool, line_w: u64, w: u64) -> u64 {
    let base = if broke { 0 } else { line_w };
    if base <= 18446744073709551615 - w {
        base + w
    } else {
        18446744073709551615
    }
}

/// `Runtime.addBinding` decision, in V8's order: parameter types, then exclusivity, then the
/// context id. Outcomes: 0 accept and install a V8 function in the main world now; 1 accept with
/// no main-world install (the scope does not reach it, or the main context already has the name
/// active); 2 malformed parameters (-32602); 3 executionContextId with executionContextName
/// (-32602); 4 unknown executionContextId (-32602). `already_in_main` is `inMain(name)`.
#[inline]
pub fn binding_add_decision(
    well_typed: bool,
    has_ctx_id: bool,
    ctx_found: bool,
    ctx_is_main: bool,
    has_ctx_name: bool,
    ctx_name_is_main: bool,
    already_in_main: bool,
) -> u8 {
    if !well_typed {
        2
    } else if has_ctx_id && has_ctx_name {
        3
    } else if has_ctx_id && !ctx_found {
        4
    } else if has_ctx_id {
        if ctx_is_main && !already_in_main {
            0
        } else {
            1
        }
    } else if has_ctx_name {
        if ctx_name_is_main && !already_in_main {
            0
        } else {
            1
        }
    } else if !already_in_main {
        0
    } else {
        1
    }
}

/// Where one page call goes. Slot codes: 0 none, 1 V8 binding function, 2 controller-exposed
/// function (any other code is none). Route codes: 0 not a binding, 1 emit, 2 silent, 3 invalid
/// arguments, 4 wire, 5 wire silent, 6 no carrier.
#[inline]
pub fn binding_call_route(
    slot: u8,
    argc: u32,
    first_is_string: bool,
    subscribed: bool,
    carrier_slot: u8,
    carrier_subscribed: bool,
) -> u8 {
    if slot == 1 {
        if argc == 1 && first_is_string {
            if subscribed {
                1
            } else {
                2
            }
        } else {
            3
        }
    } else if slot == 2 {
        if carrier_slot == 1 {
            if carrier_subscribed {
                4
            } else {
                5
            }
        } else {
            6
        }
    } else {
        0
    }
}

/// Playwright's `serializeAsCallArgument` form by JavaScript value kind. Kind codes: 0 undefined,
/// 1 null, 2 boolean, 3 finite number other than -0, 4 NaN, 5 +Infinity, 6 -Infinity, 7 -0,
/// 8 string, 9 bigint, 10 symbol, 11 array, 12 object, 13 function; codes from 14 up read as
/// undefined. Form codes: 0 raw string, 1 raw number, 2 raw boolean, 3 undefined, 4 null,
/// 5 NaN, 6 Infinity, 7 -Infinity, 8 -0, 9 bigint, 10 array, 11 object, 12 JSON null.
#[inline]
pub fn binding_arg_form(kind: u8) -> u8 {
    if kind == 0 {
        3
    } else if kind == 1 {
        4
    } else if kind == 2 {
        2
    } else if kind == 3 {
        1
    } else if kind == 4 {
        5
    } else if kind == 5 {
        6
    } else if kind == 6 {
        7
    } else if kind == 7 {
        8
    } else if kind == 8 {
        0
    } else if kind == 9 {
        9
    } else if kind == 10 {
        3
    } else if kind == 11 {
        10
    } else if kind == 12 {
        11
    } else if kind == 13 {
        12
    } else {
        3
    }
}

/// CDP navigation event delivery (`MoliSpec.HeldCdp.deliveredCode`). Event codes: 0
/// frameStartedLoading, 1 lifecycle init, 2 Runtime.executionContextsCleared, 3 frameNavigated,
/// 4 Runtime.executionContextCreated, 5 commit, 6 domContentEventFired, 7 DOMContentLoaded,
/// 8 loadEventFired, 9 load, 10 frameStoppedLoading, 11 networkAlmostIdle, 12 networkIdle.
/// Page events need `Page.enable`, lifecycle events need it and `setLifecycleEventsEnabled`,
/// Runtime events need `Runtime.enable`. Any other code is never delivered.
pub fn cdp_nav_event_delivered(event: u8, page: bool, lifecycle: bool, runtime: bool) -> bool {
    if event == 0 || event == 3 || event == 6 || event == 8 || event == 10 {
        page
    } else if event == 1 || event == 5 || event == 7 || event == 9 || event == 11 || event == 12 {
        page && lifecycle
    } else if event == 2 || event == 4 {
        runtime
    } else {
        false
    }
}

/// Lifecycle events replayed by `Page.setLifecycleEventsEnabled(true)`
/// (`MoliSpec.HeldCdp.replayedCode`): commit, DOMContentLoaded, load, networkAlmostIdle,
/// networkIdle. `init` is never replayed.
pub fn cdp_lifecycle_replayed(event: u8) -> bool {
    event == 5 || event == 7 || event == 9 || event == 11 || event == 12
}

/// A target is created paused when it auto-attaches, waits for the debugger and is new
/// (`MoliSpec.HeldCdp.startPaused`).
pub fn cdp_target_start_paused(
    auto_attach: bool,
    wait_for_debugger: bool,
    new_target: bool,
) -> bool {
    auto_attach && wait_for_debugger && new_target
}

/// `Runtime.runIfWaitingForDebugger` releases a held start (`MoliSpec.HeldCdp.releases`).
pub fn cdp_debugger_release(paused: bool) -> bool {
    paused
}

/// `document.hasFocus()` is system focus or focus emulation (`MoliSpec.HeldCdp.effective`).
pub fn cdp_focus_effective(system_focused: bool, emulated: bool) -> bool {
    system_focused || emulated
}

/// The focus transition: 0 nothing, 1 window and element focus, 2 window and element blur.
/// Nonzero exactly when the effective focus changes (`MoliSpec.HeldCdp.focusChange`).
pub fn cdp_focus_change(
    was_system: bool,
    was_emulated: bool,
    now_system: bool,
    now_emulated: bool,
) -> u8 {
    let was = was_system || was_emulated;
    let now = now_system || now_emulated;
    if was == now {
        0
    } else if now {
        1
    } else {
        2
    }
}

/// `Browser.setDownloadBehavior` parameter check (`MoliSpec.HeldCdp.paramsCode`): 0 accept,
/// 1 unknown browser context, 2 behavior outside deny(0)/allow(1)/allowAndName(2)/default(3),
/// 3 downloadPath required by allow and allowAndName.
pub fn cdp_download_params(behavior: u8, has_path: bool, context_known: bool) -> u8 {
    if !context_known {
        1
    } else if behavior > 3 {
        2
    } else if (behavior == 1 || behavior == 2) && !has_path {
        3
    } else {
        0
    }
}

/// Where a download is routed (`MoliSpec.HeldCdp.routeCode`): 0 cancel (deny, default and an
/// unknown behavior), 1 save under the suggested name (allow), 2 save under the guid
/// (allowAndName).
pub fn cdp_download_route(behavior: u8) -> u8 {
    if behavior == 1 {
        1
    } else if behavior == 2 {
        2
    } else {
        0
    }
}

/// Whether a response is a download (`MoliSpec.HeldCdp.isDownload`): an attachment, a
/// non-renderable type, or a `download` attribute the page honours.
pub fn cdp_is_download(
    attachment: bool,
    renderable: bool,
    download_attr: bool,
    attr_honoured: bool,
) -> bool {
    attachment || !renderable || (download_attr && attr_honoured)
}

/// A byte of a suggested download name after sanitizing (`MoliSpec.HeldCdp.nameByte`): control
/// bytes and `/ \ : * ? " < > |` become `_` (95).
pub fn cdp_download_name_byte(b: u8) -> u8 {
    if b < 32
        || b == 127
        || b == 47
        || b == 92
        || b == 58
        || b == 42
        || b == 63
        || b == 34
        || b == 60
        || b == 62
        || b == 124
    {
        95
    } else {
        b
    }
}

/// Whether the sanitized name falls back to `download` (`MoliSpec.HeldCdp.fallback`): it is
/// empty, `.` or `..`. `first` and `second` are 0 past the end of the name.
pub fn cdp_download_name_fallback(len: u64, first: u8, second: u8) -> bool {
    if len == 0 {
        true
    } else if len == 1 {
        first == 46
    } else if len == 2 {
        first == 46 && second == 46
    } else {
        false
    }
}

/// Download progress (`MoliSpec.HeldCdp.progressCode`): 0 in progress, 1 completed (finished,
/// not canceled, and the body is whole), 2 canceled (a canceled or short body).
pub fn cdp_download_progress(received: u64, total: u64, finished: bool, canceled: bool) -> u8 {
    if canceled {
        2
    } else if !finished {
        0
    } else if total == 0 || received == total {
        1
    } else {
        2
    }
}

/// Whether a stored response may be selected (`MoliSpec.HeldCdp.readAllowed`): never with the
/// cache disabled, nor for a proxied or credentialed request.
pub fn cdp_cache_read_allowed(disabled: bool, proxied: bool, credentialed: bool) -> bool {
    !disabled && !proxied && !credentialed
}

/// Whether a response may be stored (`MoliSpec.HeldCdp.writeAllowed`). The disabled flag does
/// not take part: the Fetch `reload` mode still stores.
pub fn cdp_cache_write_allowed(
    _disabled: bool,
    proxied: bool,
    credentialed: bool,
    cacheable: bool,
) -> bool {
    !proxied && !credentialed && cacheable
}

/// Request headers added with the cache disabled (`MoliSpec.HeldCdp.noCacheHeaders`): bit 0
/// adds `Pragma: no-cache`, bit 1 adds `Cache-Control: no-cache`, each only when absent.
pub fn cdp_cache_request_headers(disabled: bool, has_pragma: bool, has_cache_control: bool) -> u8 {
    if !disabled {
        0
    } else {
        let pragma = if has_pragma { 0 } else { 1 };
        let cache_control = if has_cache_control { 0 } else { 2 };
        pragma + cache_control
    }
}

/// One performance counter update (`MoliSpec.HeldCdp.counterStep`): a saturating add while
/// enabled, unchanged while disabled. The room `2^64 - 1 - inc` never underflows.
pub fn cdp_perf_counter_step(enabled: bool, acc: u64, inc: u64) -> u64 {
    if !enabled {
        acc
    } else if acc <= 18446744073709551615 - inc {
        acc + inc
    } else {
        18446744073709551615
    }
}

/// Whether `Log.enable` or `Audits.enable` replays the page store
/// (`MoliSpec.HeldCdp.enableReplays`): only when the domain was off.
pub fn cdp_stream_enable_replays(was_enabled: bool) -> bool {
    !was_enabled
}

/// Whether a full store drops its oldest entry before a push (`MoliSpec.HeldCdp.evicts`).
pub fn cdp_stream_evicts(len: u32, cap: u32) -> bool {
    cap <= len
}

/// Whether a stored entry is a `Log.entryAdded` (`MoliSpec.HeldCdp.logEntryCode`): the CDP
/// LogEntry sources 0 through 12. Console API calls (13) and uncaught exceptions (14) are
/// reported by `Runtime` events, never by `Log`.
pub fn cdp_log_entry(source: u8) -> bool {
    source <= 12
}

/// Mixed-content status (`MoliSpec.HeldCdp.mixedStatus`): 0 not mixed, 1 automatically
/// upgraded (an upgradeable request to a host name), 2 blocked. An `Audits` MixedContentIssue
/// is sent exactly when the status is nonzero.
pub fn cdp_mixed_content(
    client_secure: bool,
    url_trustworthy: bool,
    top_level: bool,
    upgradeable: bool,
    host_is_ip: bool,
) -> u8 {
    if client_secure && !url_trustworthy && !top_level {
        if upgradeable && !host_is_ip {
            1
        } else {
            2
        }
    } else {
        0
    }
}

/// Cookie verdict (`MoliSpec.HeldCdp.cookieVerdict`): 0 store; 1 exclude a SameSite=None cookie
/// without Secure (reported as ExcludeSameSiteNoneInsecure); 2 exclude a Secure cookie from an
/// insecure origin (no issue).
pub fn cdp_cookie_verdict(secure: bool, same_site_none: bool, origin_secure: bool) -> u8 {
    if secure && !origin_secure {
        2
    } else if same_site_none && !secure {
        1
    } else {
        0
    }
}

/// Grid length (`MoliSpec.Grid.lenFields`, CSS Grid 7.2.1): a length is itself; a percentage
/// (`pct`, in millionths of its basis) of a definite basis is that part of it, rounded down to a
/// unit; a percentage of an indefinite basis is unresolved (`false`). Production keeps `basis` and
/// `value` below 2^32, so the product fits `u64`.
#[inline]
pub fn grid_len(pct: bool, value: u64, definite: bool, basis: u64) -> (bool, u64) {
    if pct {
        if definite {
            (true, basis * value / 1_000_000)
        } else {
            (false, 0)
        }
    } else {
        (true, value)
    }
}

/// Initial sizes of a track (`MoliSpec.Grid.initFields`, CSS Grid 12.4). A breadth code is `0`
/// fixed, `1` auto, `2` min-content, `3` max-content, `4` flexible (any other reads as auto). A
/// fixed minimum gives the base size; a fixed maximum gives a finite growth limit, raised to the
/// base size if below it; any other maximum gives an infinite one `(base, false, 0)`.
#[inline]
pub fn grid_track_init(min_kind: u8, min_val: u64, max_kind: u8, max_val: u64) -> (u64, bool, u64) {
    let base = if min_kind == 0 { min_val } else { 0 };
    if max_kind == 0 {
        let limit = if base <= max_val { max_val } else { base };
        (base, true, limit)
    } else {
        (base, false, 0)
    }
}

/// One item's contributions applied to a track (`MoliSpec.Grid.contributeFields`, CSS Grid 12.5
/// steps 2 and 4). The base size takes the minimum contribution (min-content or max-content for
/// those minimums, the minimum contribution for `auto` and flexible minimums), and the growth limit
/// takes the min-content (`min-content` maximum) or max-content contribution (`auto` and
/// `max-content` maximums), with an infinite limit becoming finite; the limit is then raised to the
/// base size. Fixed and flexible maximums leave the limit unchanged.
#[inline]
pub fn grid_track_contribute(
    min_kind: u8,
    max_kind: u8,
    base: u64,
    has_limit: bool,
    limit: u64,
    minimum: u64,
    min_c: u64,
    max_c: u64,
) -> (u64, bool, u64) {
    let b = if min_kind == 0 {
        base
    } else if min_kind == 2 {
        grid_max(base, min_c)
    } else if min_kind == 3 {
        grid_max(base, max_c)
    } else {
        grid_max(base, minimum)
    };
    let (lim_has, lim) = if max_kind == 0 || max_kind == 4 {
        (has_limit, limit)
    } else {
        let c = if max_kind == 2 { min_c } else { max_c };
        if has_limit {
            (true, grid_max(limit, c))
        } else {
            (true, c)
        }
    };
    if lim_has {
        (b, true, grid_max(b, lim))
    } else {
        (b, false, 0)
    }
}

/// Growth limit after 12.5 step 5 (`MoliSpec.Grid.limitFields`): a finite limit, or the base size
/// when the limit is infinite.
#[inline]
pub fn grid_track_limit(base: u64, has_limit: bool, limit: u64) -> u64 {
    if has_limit {
        limit
    } else {
        base
    }
}

/// Free space left for the flexible tracks (`MoliSpec.Grid.leftoverOf`, CSS Grid 12.7.1 step 1):
/// the space to fill less the used space, floored at zero.
#[inline]
pub fn grid_fr_leftover(space: u64, used: u64) -> u64 {
    if used <= space {
        space - used
    } else {
        0
    }
}

/// Divisor of the hypothetical fr size (`MoliSpec.Grid.frTotal`, CSS Grid 12.7.1): the flex
/// factor sum, floored at one `1fr` (`1_000_000` millionths).
#[inline]
pub fn grid_fr_total(flex_sum: u64) -> u64 {
    if flex_sum < 1_000_000 {
        1_000_000
    } else {
        flex_sum
    }
}

/// Whether a flexible track violates 12.7.1 step 4 (`MoliSpec.Grid.violatesOf`): an unfrozen
/// track whose share at the hypothetical fr size, `leftover * flex / total`, is below its base
/// size.
#[inline]
pub fn grid_fr_violates(leftover: u32, total: u32, base: u32, flex: u32, frozen: bool) -> bool {
    if frozen {
        false
    } else {
        (leftover as u64) * (flex as u64) < (base as u64) * (total as u64)
    }
}

/// Used size of one track in 12.7 (`MoliSpec.Grid.frSizeOf`): an inflexible (frozen) track keeps
/// its base size; a flexible one takes the larger of its base size and its share `share`.
#[inline]
pub fn grid_fr_size(frozen: bool, base: u64, share: u64) -> u64 {
    if frozen {
        base
    } else if base <= share {
        share
    } else {
        base
    }
}

/// Comparison of two ratios `n1 / d1 <= n2 / d2` (`MoliSpec.Grid.ratioLe`), by cross products
/// (used by the indefinite free space of 12.7). Both denominators are positive in production.
#[inline]
pub fn grid_ratio_le(n1: u32, d1: u32, n2: u32, d2: u32) -> bool {
    (n1 as u64) * (d2 as u64) <= (n2 as u64) * (d1 as u64)
}

/// Used size of a flexible track at the flex fraction `n / d` (`MoliSpec.Grid.frApply`, CSS Grid
/// 12.7 with an indefinite free space): its share `(n * flex + d / 2) / d` rounded to the nearest
/// unit, or its base size if that is larger. `d` is positive.
#[inline]
pub fn grid_fr_apply(base: u64, n: u32, d: u32, flex: u32) -> u64 {
    let share = ((n as u64) * (flex as u64) + (d as u64) / 2) / (d as u64);
    if base <= share {
        share
    } else {
        base
    }
}

/// Start of the next track (`MoliSpec.Grid.nextStart`, CSS Grid 11.1): one track size and one
/// gutter after the start of the track before.
#[inline]
pub fn grid_next_start(start: u64, size: u64, gap: u64) -> u64 {
    start + size + gap
}

/// Size of a grid area spanning `n` tracks whose sizes sum to `sum` (`MoliSpec.Grid.spanSizeOf`,
/// CSS Grid 12.1): the sizes and the `n - 1` gutters between them; a span below one is read as one.
#[inline]
pub fn grid_span_size(sum: u64, n: u32, gap: u64) -> u64 {
    let m = if n == 0 { 0 } else { (n - 1) as u64 };
    sum + m * gap
}

/// Number of repetitions of an `auto-fill` or `auto-fit` track list (`MoliSpec.Grid.autoRepeat`,
/// CSS Grid 7.2.3.2): the largest `k` with `base + k * unit <= avail + gap`, and one when none
/// fits or the unit is empty.
#[inline]
pub fn grid_auto_repeat(avail: u64, gap: u64, base: u64, unit: u64) -> u64 {
    if unit == 0 {
        1
    } else {
        let room = if base <= avail + gap {
            avail + gap - base
        } else {
            0
        };
        let k = room / unit;
        if k == 0 {
            1
        } else {
            k
        }
    }
}

/// A resolved grid line (`MoliSpec.Grid.lineFields`, CSS Grid 8.3): `k` counts from the explicit
/// grid's start edge (`neg` false) or its end edge (`neg` true), with `origin` implicit lines
/// before the explicit grid and `lines` explicit lines. Returns whether the line resolves, and its
/// index. Line `0` never resolves.
#[inline]
pub fn grid_line(origin: u32, lines: u32, neg: bool, k: u32) -> (bool, u32) {
    if k == 0 {
        (false, 0)
    } else if neg {
        if k <= origin + lines {
            (true, origin + lines - k)
        } else {
            (false, 0)
        }
    } else {
        (true, origin + (k - 1))
    }
}

/// Placement of one item in one axis (`MoliSpec.Grid.placeFields`, CSS Grid 8.3.1). An edge code
/// is `1` a line (resolved index), `2` a span, and `0` (or any other) auto. Returns whether the
/// placement is definite, its start line and its span: two lines in the wrong order swap, equal
/// lines give a single track, a lone line spans one track, and a span takes the start from the
/// other line.
#[inline]
pub fn grid_axis_place(
    start_kind: u8,
    start_val: u32,
    end_kind: u8,
    end_val: u32,
) -> (bool, u32, u32) {
    if start_kind == 1 {
        if end_kind == 1 {
            if start_val < end_val {
                (true, start_val, end_val - start_val)
            } else if end_val < start_val {
                (true, end_val, start_val - end_val)
            } else {
                (true, start_val, 1)
            }
        } else if end_kind == 2 {
            let n = if end_val == 0 { 1 } else { end_val };
            (true, start_val, n)
        } else {
            (true, start_val, 1)
        }
    } else if start_kind == 2 {
        let n = if start_val == 0 { 1 } else { start_val };
        if end_kind == 1 {
            let st = if end_val > n { end_val - n } else { 0 };
            (true, st, n)
        } else {
            (false, 0, n)
        }
    } else if end_kind == 1 {
        let st = if end_val > 0 { end_val - 1 } else { 0 };
        (true, st, 1)
    } else if end_kind == 2 {
        let n = if end_val == 0 { 1 } else { end_val };
        (false, 0, n)
    } else {
        (false, 0, 1)
    }
}

/// Lines an item needs before line `0` (`MoliSpec.Grid.deficitFields`, CSS Grid 8.3.1): an
/// automatic start with an end line `b` needs `1 - b` lines when `b` is zero; a span with an end
/// line needs `span - b` when the span reaches before it. Other placements need none.
#[inline]
pub fn grid_axis_deficit(start_kind: u8, start_val: u32, end_kind: u8, end_val: u32) -> u32 {
    if start_kind == 1 {
        0
    } else if start_kind == 2 {
        if end_kind == 1 {
            let n = if start_val == 0 { 1 } else { start_val };
            if n > end_val {
                n - end_val
            } else {
                0
            }
        } else {
            0
        }
    } else if end_kind == 1 {
        if end_val == 0 {
            1
        } else {
            0
        }
    } else {
        0
    }
}

/// Whether two runs of lines share a track (`MoliSpec.Grid.meet`, CSS Grid 8.5): `[a, a + n)` and
/// `[b, b + m)` overlap.
#[inline]
pub fn grid_meet(a: u32, n: u32, b: u32, m: u32) -> bool {
    a < b + m && b < a + n
}

/// Whether a column span fits the implicit grid (`MoliSpec.Grid.fitsCols`, CSS Grid 8.5 step 4):
/// the span starting at `c` with `n` tracks ends at or before `cols`.
#[inline]
pub fn grid_fits(c: u32, n: u32, cols: u32) -> bool {
    c + n <= cols
}

/// Column where the search starts in row `r` (`MoliSpec.Grid.rowFrom`, CSS Grid 8.5 step 4): the
/// cursor's column in the cursor's row `r0`, and the start-most column line in every other row.
#[inline]
pub fn grid_row_from(r0: u32, c0: u32, r: u32) -> u32 {
    if r == r0 {
        c0
    } else {
        0
    }
}

/// Row an item locked to a column starts in (`MoliSpec.Grid.lockedStart`, CSS Grid 8.5 step 2):
/// the next row when the cursor's column `cs` is before the item's column `c`, else row `r`.
#[inline]
pub fn grid_locked_start(cs: u32, r: u32, c: u32) -> u32 {
    if cs < c {
        r + 1
    } else {
        r
    }
}

/// The larger of two sizes (`MoliSpec.Grid.maxN`).
#[inline]
pub fn grid_max(a: u64, b: u64) -> u64 {
    if a <= b {
        b
    } else {
        a
    }
}

/// Alignment mode of an item's `*-self` (`MoliSpec.Grid.selfMode`, CSS Box Alignment 6.1 and 6.2):
/// `auto` (`0`) takes the container's `*-items` mode, and `normal` (`1`) when that is `auto` too.
#[inline]
pub fn grid_self_mode(self_code: u8, items_code: u8) -> u8 {
    if self_code == 0 {
        if items_code == 0 {
            1
        } else {
            items_code
        }
    } else {
        self_code
    }
}

/// Whether an item is stretched to its area (`MoliSpec.Grid.stretches`, CSS Box Alignment 6.1 and
/// CSS Grid 6.6): its size is `auto` and the mode is `stretch` (`2`), or `normal` (`1`) on an item
/// without a preferred aspect ratio.
#[inline]
pub fn grid_stretches(mode: u8, auto_size: bool, ratio: bool) -> bool {
    if auto_size {
        mode == 2 || (mode == 1 && !ratio)
    } else {
        false
    }
}

/// Offset of an item in its area (`MoliSpec.Grid.alignOffset`, CSS Box Alignment 4.4, 6.1 to 6.3):
/// `(before, magnitude)` where `before` marks an offset toward the start. Zero for `start` (`3`),
/// `stretch` and `normal`; the free space for `end` (`4`); half of it, rounded toward zero, for
/// `center` (`5`). A safe alignment (`safe`) of an overflowing item is `start`.
#[inline]
pub fn grid_align_offset(mode: u8, safe: bool, area: u64, size: u64) -> (bool, u64) {
    let over = area < size;
    let d = if over { size - area } else { area - size };
    if safe && over {
        (false, 0)
    } else if mode == 4 {
        (over, d)
    } else if mode == 5 {
        (over, d / 2)
    } else {
        (false, 0)
    }
}

/// Lookup type after Extension resolution (`MoliSpec.Shaping.effType`, OpenType GSUB type 7
/// and GPOS type 9). An Extension subtable is read as its `extensionLookupType`; an Extension
/// that names the Extension type again is invalid and reads as `0`, which is never applied.
#[inline]
pub fn font_lookup_type(gpos: bool, lookup_type: u16, ext_type: u16) -> u16 {
    let ext: u16 = if gpos { 9 } else { 7 };
    if lookup_type == ext {
        if ext_type == ext {
            0
        } else {
            ext_type
        }
    } else {
        lookup_type
    }
}

/// Whether a lookup flag skips a glyph of GDEF class `class` (`MoliSpec.Shaping.skipped`):
/// bit 1 skips bases (class 1), bit 2 ligatures (class 2), and marks (class 3) follow bit 3
/// (`IGNORE_MARKS`), else the mark filtering set (bit 4) or the mark attachment class in the
/// high byte. Class 0 and class 4 glyphs are never skipped.
#[inline]
pub fn font_glyph_skipped(flag: u16, class: u8, mark_class: u8, in_set: bool) -> bool {
    if class == 1 {
        (flag / 2) % 2 == 1
    } else if class == 2 {
        (flag / 4) % 2 == 1
    } else if class == 3 {
        let mark_filter = if (flag / 16) % 2 == 1 {
            if in_set {
                false
            } else {
                true
            }
        } else {
            flag / 256 != 0 && flag / 256 != mark_class as u16
        };
        (flag / 8) % 2 == 1 || mark_filter
    } else {
        false
    }
}

/// One step of the ligature component walk (`MoliSpec.Shaping.ligStep`): `0` the input has
/// ended (fail, nothing is read), `1` a skipped glyph (keep it and move on), `2` the next
/// component (take it), `3` a glyph that is neither (fail).
#[inline]
pub fn font_lig_step(in_bounds: bool, skipped: bool, equal: bool) -> u8 {
    if in_bounds {
        if skipped {
            1
        } else if equal {
            2
        } else {
            3
        }
    } else {
        0
    }
}

/// Whether a feature code is on (`MoliSpec.Shaping.featureOn` of `Feat.ofCode`): codes `0`
/// ccmp, `1` locl, `2` rlig, `5` calt, `8` kern, `9` mark, `10` mkmk are always on; `3` liga
/// and `4` clig follow the zero letter-spacing flag; `6` dlig, `7` hlig and any other code
/// are off.
#[inline]
pub fn font_feature_on(code: u8, spacing_zero: bool) -> bool {
    if code == 3 || code == 4 {
        spacing_zero
    } else {
        code == 0 || code == 1 || code == 2 || code == 5 || code == 8 || code == 9 || code == 10
    }
}

/// A font-unit magnitude scaled to 1/64 px (`MoliSpec.Shaping.scaleN`): `mag * size64 / upem`
/// rounded to nearest with ties up, where `size64` is the size in 1/64 px. The sign is applied
/// by the caller. Callers keep `mag < 2^20`, `size64 < 2^32` and `upem < 2^16`, so the
/// product fits `u64`.
#[inline]
pub fn font_scale(mag: u64, size64: u64, upem: u64) -> u64 {
    if upem == 0 {
        0
    } else {
        (2 * mag * size64 + upem) / (2 * upem)
    }
}

/// A glyph can carry a mark attached to it (`MoliSpec.Shaping.baseCand`): every class but
/// mark (class 3) can be a base.
#[inline]
pub fn font_mark_base_candidate(class: u8) -> bool {
    class != 3
}

/// Whether a mark attaches to a base (`MoliSpec.Shaping.attaches`): both are covered by the
/// lookup, a base exists, and both anchors are present.
#[inline]
pub fn font_mark_attach(mark_cov: bool, has_base: bool, base_cov: bool, anchor: bool) -> bool {
    mark_cov && has_base && base_cov && anchor
}

/// Whether letter-spacing follows a glyph (`MoliSpec.Shaping.spAfter`): spacing goes after the
/// last glyph of a run and after each glyph whose successor starts a new cluster.
#[inline]
pub fn font_spacing_after(last: bool, next_cont: bool) -> bool {
    if last {
        true
    } else if next_cont {
        false
    } else {
        true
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
