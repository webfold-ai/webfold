// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.

//! Cache storage and freshness policy derived from HTTP request and response
//! headers (RFC 9111 subset), as enforced by moli's conservative disk cache.

use url::Url;

use crate::html_extract::algebra::{cache_entry_stale, cache_expires_at};

use super::date::parse_http_date_clamped_unix_ms;
use super::fields::{
    decode_header_value, headers_to_strings, split_outside_quoted_strings, unquote_parameter_value,
};

/// Cache storage and freshness policy derived from response headers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HttpCacheResponsePolicy {
    pub store: bool,
    pub expires_at_unix_ms: Option<u64>,
}

/// Parses the subset of HTTP response cache policy enforced by the cache.
pub fn response_cache_policy(headers: &[(String, Vec<u8>)]) -> HttpCacheResponsePolicy {
    let mut store = true;
    let mut requires_validation = false;
    let mut max_age_seconds = None;
    let mut expires_header_unix_ms = None;
    let mut date_unix_ms = None;
    let mut age_seconds = 0u64;
    // RFC 9111 4.2.1: a repeated `max-age` or `Expires` is judged by its first
    // occurrence; later occurrences are ignored.
    let mut max_age_seen = false;
    let mut expires_seen = false;

    for (name, value) in headers {
        let value = decode_header_value(value);
        if name.eq_ignore_ascii_case("cache-control") {
            // A quoted directive argument may contain `,`, as in
            // `private="Set-Cookie, X-Auth"`, so splitting on every comma
            // would read the argument's own text as further directives.
            for directive in split_outside_quoted_strings(&value, ',')
                .into_iter()
                .map(str::trim)
            {
                let (directive_name, directive_value) = directive
                    .split_once('=')
                    .map(|(name, value)| (name.trim(), Some(unquote_parameter_value(value.trim()))))
                    .unwrap_or((directive, None));
                let directive_value = directive_value.as_deref();
                if directive_name.eq_ignore_ascii_case("no-store")
                    || directive_name.eq_ignore_ascii_case("private")
                {
                    store = false;
                } else if directive_name.eq_ignore_ascii_case("no-cache") {
                    requires_validation = true;
                } else if directive_name.eq_ignore_ascii_case("max-age") && !max_age_seen {
                    max_age_seen = true;
                    // An invalid delta-seconds is not a lifetime: the response is stale
                    // (RFC 9111 4.2.1 treats invalid freshness information as stale).
                    max_age_seconds = Some(
                        directive_value
                            .and_then(parse_delta_seconds)
                            .unwrap_or_default(),
                    );
                }
            }
        } else if name.eq_ignore_ascii_case("pragma") {
            // HTTP/1.0 caches treat Pragma: no-cache like a storage opt-out.
            if value
                .split(',')
                .map(str::trim)
                .any(|directive| directive.eq_ignore_ascii_case("no-cache"))
            {
                store = false;
            }
        } else if name.eq_ignore_ascii_case("expires") && !expires_seen {
            expires_seen = true;
            // RFC 9111 5.3: an invalid `Expires` is a date in the past, so the response is
            // stale at once. A valid date before 1970 is the epoch, which is also in the past.
            expires_header_unix_ms =
                Some(parse_http_date_clamped_unix_ms(&value).unwrap_or_default());
        } else if name.eq_ignore_ascii_case("date") {
            if let Some(ms) = parse_http_date_clamped_unix_ms(&value) {
                date_unix_ms = Some(ms);
            }
        } else if name.eq_ignore_ascii_case("age") {
            if let Some(seconds) = parse_delta_seconds(value.trim()) {
                age_seconds = seconds;
            }
        }
    }

    // Cache-Control: no-cache is not a storage opt-out. It permits storing the
    // body, but every reuse must validate with the origin server first.
    let expires_at_unix_ms = (!requires_validation)
        .then(|| {
            cache_expires_at_unix_ms(
                unix_now_ms(),
                max_age_seconds,
                expires_header_unix_ms,
                date_unix_ms,
                age_seconds,
            )
        })
        .flatten();

    HttpCacheResponsePolicy {
        store,
        expires_at_unix_ms,
    }
}

/// Returns the response cache policy only when response parts are safe to store
/// before request-specific `Vary` matching is considered.
///
/// Redirected responses, responses whose final URL differs from the request URL,
/// responses carrying `Set-Cookie`, and statuses outside the cacheable set are
/// refused.
pub fn cacheable_response_parts_policy(
    request_url: &Url,
    final_url: &Url,
    status: u16,
    headers: &[(String, Vec<u8>)],
    redirected: bool,
) -> Option<HttpCacheResponsePolicy> {
    if !cacheable_response_status(status)
        || redirected
        || final_url != request_url
        || headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
    {
        return None;
    }
    let policy = response_cache_policy(headers);
    policy.store.then_some(policy)
}

fn cacheable_response_status(status: u16) -> bool {
    (200..300).contains(&status) || matches!(status, 301 | 302 | 303 | 307 | 308)
}

/// True when a stored entry must be revalidated or refetched before reuse.
pub fn cached_response_is_stale(expires_at_unix_ms: Option<u64>, force_validate: bool) -> bool {
    cached_response_is_stale_at(unix_now_ms(), expires_at_unix_ms, force_validate)
}

fn cached_response_is_stale_at(
    now_ms: u64,
    expires_at_unix_ms: Option<u64>,
    force_validate: bool,
) -> bool {
    cache_entry_stale(
        expires_at_unix_ms.is_some(),
        expires_at_unix_ms.unwrap_or_default(),
        now_ms,
        force_validate,
    )
}

/// True when a stored entry is still fresh and marked `immutable`, so the
/// request can skip revalidation entirely.
pub fn cached_response_is_fresh_immutable(
    headers: &[(String, Vec<u8>)],
    expires_at_unix_ms: Option<u64>,
) -> bool {
    cached_response_is_fresh_immutable_at(unix_now_ms(), headers, expires_at_unix_ms)
}

fn cached_response_is_fresh_immutable_at(
    now_ms: u64,
    headers: &[(String, Vec<u8>)],
    expires_at_unix_ms: Option<u64>,
) -> bool {
    let headers = headers_to_strings(headers);
    !cached_response_is_stale_at(now_ms, expires_at_unix_ms, false)
        && headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("cache-control"))
            .flat_map(|(_, value)| split_outside_quoted_strings(value, ','))
            .map(str::trim)
            .any(|directive| {
                directive
                    .split_once('=')
                    .map(|(name, _)| name.trim())
                    .unwrap_or(directive)
                    .eq_ignore_ascii_case("immutable")
            })
}

/// True when a request header forces the cache to validate rather than reuse.
pub fn request_header_requires_validation(name: &str, value: &str) -> bool {
    if name.eq_ignore_ascii_case("cache-control") {
        request_cache_control_requires_validation(value)
    } else if name.eq_ignore_ascii_case("pragma") {
        request_pragma_requires_validation(value)
    } else {
        false
    }
}

/// True when a request `Cache-Control` value contains `no-cache` or `max-age=0`.
pub fn request_cache_control_requires_validation(value: &str) -> bool {
    split_outside_quoted_strings(value, ',')
        .into_iter()
        .map(str::trim)
        .any(|directive| {
            let (name, value) = directive
                .split_once('=')
                .map(|(name, value)| (name.trim(), Some(unquote_parameter_value(value.trim()))))
                .unwrap_or((directive, None));
            name.eq_ignore_ascii_case("no-cache")
                || (name.eq_ignore_ascii_case("max-age") && value.as_deref() == Some("0"))
        })
}

/// True when a request `Pragma` value contains `no-cache`.
pub fn request_pragma_requires_validation(value: &str) -> bool {
    split_outside_quoted_strings(value, ',')
        .into_iter()
        .map(str::trim)
        .any(|directive| directive.eq_ignore_ascii_case("no-cache"))
}

/// Computes the expiry instant. `max-age` wins over `Expires`; apparent age
/// (from `Date`) and `Age` are subtracted from a `max-age` lifetime.
pub fn cache_expires_at_unix_ms(
    now_ms: u64,
    max_age_seconds: Option<u64>,
    expires_header_unix_ms: Option<u64>,
    date_unix_ms: Option<u64>,
    age_seconds: u64,
) -> Option<u64> {
    let (has_expiry, expires_at_ms) = cache_expires_at(
        now_ms,
        max_age_seconds.is_some(),
        max_age_seconds.unwrap_or_default().saturating_mul(1000),
        expires_header_unix_ms.is_some(),
        expires_header_unix_ms.unwrap_or_default(),
        date_unix_ms.is_some(),
        date_unix_ms.unwrap_or_default(),
        age_seconds.saturating_mul(1000),
    );
    has_expiry.then_some(expires_at_ms)
}

/// RFC 9111 1.2.1 delta-seconds: `1*DIGIT`, with no sign, and saturated at the largest
/// word when it does not fit (RFC 9111 1.2.2 allows the largest representable value).
fn parse_delta_seconds(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(text.bytes().fold(0u64, |seconds, digit| {
        seconds
            .saturating_mul(10)
            .saturating_add(u64::from(digit - b'0'))
    }))
}

/// Current wall-clock time in Unix milliseconds (0 if the clock predates 1970).
pub fn unix_now_ms() -> u64 {
    super::time::unix_now_ms()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freshness_requires_expiration_to_be_strictly_after_now() {
        let immutable_headers: Vec<(String, Vec<u8>)> = vec![(
            "cache-control".to_owned(),
            b"max-age=60, immutable".to_vec(),
        )];

        assert!(!cached_response_is_stale_at(99, Some(100), false));
        assert!(cached_response_is_fresh_immutable_at(
            99,
            &immutable_headers,
            Some(100)
        ));

        assert!(cached_response_is_stale_at(100, Some(100), false));
        assert!(!cached_response_is_fresh_immutable_at(
            100,
            &immutable_headers,
            Some(100)
        ));
    }

    #[test]
    fn force_validate_marks_entry_stale_even_when_unexpired() {
        assert!(cached_response_is_stale_at(0, Some(u64::MAX), true));
        assert!(!cached_response_is_stale_at(0, Some(u64::MAX), false));
        assert!(cached_response_is_stale_at(0, None, false));
    }

    #[test]
    fn cache_freshness_max_age_accounts_for_date_and_age() {
        assert_eq!(
            cache_expires_at_unix_ms(100_000, Some(60), None, Some(70_000), 10),
            Some(130_000)
        );
        assert_eq!(
            cache_expires_at_unix_ms(100_000, Some(60), None, Some(99_000), 80),
            Some(100_000)
        );
    }

    /// RFC 9111 4.2.1: without `max-age`, the lifetime is `Expires` minus `Date`, and the
    /// response's age is subtracted from it. Here 60 s of lifetime less 20 s of age
    /// leaves 40 s from receipt.
    #[test]
    fn cache_freshness_uses_expires_when_max_age_is_absent() {
        assert_eq!(
            cache_expires_at_unix_ms(100_000, None, Some(150_000), Some(90_000), 20),
            Some(140_000)
        );
    }

    /// Without a `Date`, the lifetime is `Expires` minus the receipt time, so an absolute
    /// `Expires` in the past is stale at receipt.
    #[test]
    fn cache_freshness_expires_without_date_is_relative_to_receipt() {
        assert_eq!(
            cache_expires_at_unix_ms(100_000, None, Some(150_000), None, 0),
            Some(150_000)
        );
        assert_eq!(
            cache_expires_at_unix_ms(100_000, None, Some(90_000), None, 0),
            Some(100_000)
        );
    }

    #[test]
    fn request_cache_control_validation_honors_no_cache_and_max_age_zero() {
        assert!(request_cache_control_requires_validation("no-cache"));
        assert!(request_cache_control_requires_validation("max-age=0"));
        assert!(request_cache_control_requires_validation("max-age=\"0\""));
        assert!(!request_cache_control_requires_validation("max-age=60"));
    }

    #[test]
    fn request_pragma_validation_only_honors_no_cache() {
        assert!(request_pragma_requires_validation("no-cache"));
        assert!(request_pragma_requires_validation("foo, no-cache"));
        assert!(!request_pragma_requires_validation("max-age=0"));
        assert!(!request_header_requires_validation("pragma", "max-age=0"));
        assert!(request_header_requires_validation(
            "cache-control",
            "max-age=0"
        ));
    }

    #[test]
    fn quoted_directive_arguments_do_not_leak_further_directives() {
        // RFC 9111 lets `private` and `no-cache` carry a quoted field list,
        // and that list may contain commas.
        assert!(!request_cache_control_requires_validation(
            "max-age=600, private=\"Set-Cookie, X-Auth\""
        ));
        assert!(request_cache_control_requires_validation(
            "max-age=600, no-cache=\"Set-Cookie, X-Auth\""
        ));
        // A directive name appearing inside a quoted argument is not a
        // directive of its own.
        assert!(!request_cache_control_requires_validation(
            "max-age=600, private=\"a, no-cache, b\""
        ));
    }

    #[test]
    fn response_policy_ignores_directives_inside_a_quoted_argument() {
        let headers: Vec<(String, Vec<u8>)> = vec![(
            "Cache-Control".to_owned(),
            b"max-age=600, community=\"x, no-store, y\"".to_vec(),
        )];

        assert!(response_cache_policy(&headers).store);
    }

    #[test]
    fn response_policy_still_honours_real_directives() {
        for value in [
            "no-store",
            "private",
            "max-age=0, no-store",
            "no-store, max-age=600",
        ] {
            let headers: Vec<(String, Vec<u8>)> =
                vec![("Cache-Control".to_owned(), value.as_bytes().to_vec())];
            assert!(!response_cache_policy(&headers).store, "value={value}");
        }
        let headers: Vec<(String, Vec<u8>)> = vec![(
            "Cache-Control".to_owned(),
            b"private=\"Set-Cookie\"".to_vec(),
        )];
        assert!(!response_cache_policy(&headers).store);
    }

    #[test]
    fn no_cache_stores_but_never_sets_a_lifetime() {
        let headers: Vec<(String, Vec<u8>)> = vec![(
            "Cache-Control".to_owned(),
            b"no-cache, max-age=600".to_vec(),
        )];
        let policy = response_cache_policy(&headers);
        assert!(policy.store);
        assert_eq!(policy.expires_at_unix_ms, None);
    }

    #[test]
    fn quoted_pragma_arguments_do_not_leak_directives() {
        assert!(!request_pragma_requires_validation(
            "token=\"a, no-cache, b\""
        ));
        assert!(request_pragma_requires_validation("no-cache"));
    }

    #[test]
    fn a_trailing_backslash_does_not_manufacture_a_freshness_lifetime() {
        // `31536000\` is malformed and must not parse as one year.
        let headers: Vec<(String, Vec<u8>)> =
            vec![("Cache-Control".to_owned(), b"max-age=\"31536000\\".to_vec())];

        // An invalid max-age is stale at receipt, never a fresh year.
        assert!(cached_response_is_stale(
            response_cache_policy(&headers).expires_at_unix_ms,
            false
        ));
    }

    #[test]
    fn obsolete_expires_in_the_past_makes_the_entry_stale() {
        // RFC 850 and asctime Expires are read, not dropped: a past date is stale at receipt.
        for expires in ["Sunday, 06-Nov-94 08:49:37 GMT", "Sun Nov  6 08:49:37 1994"] {
            let headers: Vec<(String, Vec<u8>)> =
                vec![("Expires".to_owned(), expires.as_bytes().to_vec())];
            let policy = response_cache_policy(&headers);
            assert!(policy.store, "{expires}");
            let expires_at = policy.expires_at_unix_ms.expect(expires);
            assert!(expires_at <= unix_now_ms(), "{expires}");
            assert!(
                cached_response_is_stale(policy.expires_at_unix_ms, false),
                "{expires}"
            );
        }
    }

    #[test]
    fn obsolete_date_header_counts_toward_max_age_apparent_age() {
        // A `Date` of 1994 under `max-age=600` is decades old: no lifetime is left.
        // Dropping the obsolete form would grant the full 600 seconds.
        let headers: Vec<(String, Vec<u8>)> = vec![
            ("Cache-Control".to_owned(), b"max-age=600".to_vec()),
            (
                "Date".to_owned(),
                b"Sunday, 06-Nov-94 08:49:37 GMT".to_vec(),
            ),
        ];
        let policy = response_cache_policy(&headers);
        assert!(cached_response_is_stale(policy.expires_at_unix_ms, false));
    }

    #[test]
    fn expires_header_is_parsed_as_imf_fixdate() {
        let headers: Vec<(String, Vec<u8>)> = vec![(
            "Expires".to_owned(),
            b"Sun, 06 Nov 1994 08:49:37 GMT".to_vec(),
        )];
        // Expires in the past: stored, but already stale at receipt.
        let policy = response_cache_policy(&headers);
        assert!(policy.store);
        assert!(policy
            .expires_at_unix_ms
            .is_some_and(|at| at <= unix_now_ms()));
        assert!(cached_response_is_stale(policy.expires_at_unix_ms, false));
    }

    #[test]
    fn cacheable_response_parts_policy_rejects_unsafe_response_parts() {
        let request_url = Url::parse("https://example.test/app.js").unwrap();
        let other_url = Url::parse("https://example.test/other.js").unwrap();

        assert!(
            cacheable_response_parts_policy(&request_url, &request_url, 200, &[], false).is_some()
        );
        assert!(
            cacheable_response_parts_policy(&request_url, &request_url, 199, &[], false).is_none()
        );
        assert!(
            cacheable_response_parts_policy(&request_url, &request_url, 300, &[], false).is_none()
        );
        assert!(
            cacheable_response_parts_policy(&request_url, &request_url, 301, &[], false).is_some()
        );
        assert!(
            cacheable_response_parts_policy(&request_url, &request_url, 200, &[], true).is_none()
        );
        assert!(
            cacheable_response_parts_policy(&request_url, &other_url, 200, &[], false).is_none()
        );
        assert!(cacheable_response_parts_policy(
            &request_url,
            &request_url,
            200,
            &[("Set-Cookie".to_owned(), b"sid=1".to_vec())],
            false
        )
        .is_none());
        assert!(cacheable_response_parts_policy(
            &request_url,
            &request_url,
            200,
            &[("cache-control".to_owned(), b"no-store".to_vec())],
            false
        )
        .is_none());
    }

    /// Production freshness and expiry match an independent u128 specification over a finite
    /// domain. The spec uses no saturation: every value here stays far below the u128 limit.
    #[test]
    fn cache_freshness_matches_spec_over_finite_domain() {
        let nows = [0u64, 50, 100, 150];
        let max_ages = [None, Some(0u64), Some(1), Some(60)];
        let dates = [None, Some(0u64), Some(40), Some(100), Some(200)];
        let expires = [None, Some(0u64), Some(70), Some(160)];
        let ages = [0u64, 1, 30, 100];
        let mut checked = 0usize;
        for now in nows {
            for max_age in max_ages {
                for date in dates {
                    for expiry in expires {
                        for age in ages {
                            let apparent = match date {
                                Some(d) if now >= d => u128::from(now - d),
                                _ => 0,
                            };
                            let response_age = apparent.max(u128::from(age) * 1000);
                            let spec_expiry = match (max_age, expiry) {
                                (Some(seconds), _) => Some(
                                    u128::from(now)
                                        + (u128::from(seconds) * 1000).saturating_sub(response_age),
                                ),
                                (None, Some(at)) => {
                                    let base = date.map_or(u128::from(now), u128::from);
                                    Some(
                                        u128::from(now)
                                            + u128::from(at)
                                                .saturating_sub(base)
                                                .saturating_sub(response_age),
                                    )
                                }
                                (None, None) => None,
                            };
                            let actual = cache_expires_at_unix_ms(now, max_age, expiry, date, age);
                            assert_eq!(
                                actual.map(u128::from),
                                spec_expiry,
                                "now={now} max_age={max_age:?} date={date:?} expires={expiry:?} age={age}"
                            );
                            for force in [false, true] {
                                let spec_stale = force
                                    || match actual {
                                        None => true,
                                        Some(at) => u128::from(now) >= u128::from(at),
                                    };
                                assert_eq!(
                                    cached_response_is_stale_at(now, actual, force),
                                    spec_stale,
                                    "now={now} expires={actual:?} force={force}"
                                );
                                checked += 1;
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(checked, 4 * 4 * 5 * 4 * 4 * 2);
    }

    /// Expiry near the u64 limits saturates instead of wrapping, as the production code did.
    #[test]
    fn cache_expiry_saturates_at_the_u64_limit() {
        assert_eq!(
            cache_expires_at_unix_ms(u64::MAX - 5, Some(u64::MAX), None, None, 0),
            Some(u64::MAX)
        );
        assert_eq!(
            cache_expires_at_unix_ms(10, Some(u64::MAX), None, None, 0),
            Some(u64::MAX)
        );
    }

    /// RFC 9111 4.2.1: the first `max-age` decides, whether the duplicates share a header
    /// line or not, so `max-age=0` first is stale and `max-age=600` first is fresh.
    #[test]
    fn first_max_age_occurrence_decides_duplicates() {
        let stale_first: Vec<(String, Vec<u8>)> = vec![(
            "Cache-Control".to_owned(),
            b"max-age=0, max-age=600".to_vec(),
        )];
        assert!(cached_response_is_stale(
            response_cache_policy(&stale_first).expires_at_unix_ms,
            false
        ));
        let stale_first_lines: Vec<(String, Vec<u8>)> = vec![
            ("Cache-Control".to_owned(), b"max-age=0".to_vec()),
            ("Cache-Control".to_owned(), b"max-age=600".to_vec()),
        ];
        assert!(cached_response_is_stale(
            response_cache_policy(&stale_first_lines).expires_at_unix_ms,
            false
        ));
        let fresh_first: Vec<(String, Vec<u8>)> = vec![(
            "Cache-Control".to_owned(),
            b"max-age=600, max-age=0".to_vec(),
        )];
        assert!(!cached_response_is_stale(
            response_cache_policy(&fresh_first).expires_at_unix_ms,
            false
        ));
    }

    /// RFC 9111 4.2.1 and 5.3: the first `Expires` decides. An invalid one is a past date,
    /// so it makes the response stale even when a later valid `Expires` is in the future.
    #[test]
    fn first_expires_occurrence_decides_and_invalid_expires_is_expired() {
        let future = b"Fri, 31 Dec 9999 23:59:59 GMT".to_vec();
        let invalid_then_future: Vec<(String, Vec<u8>)> = vec![
            ("Expires".to_owned(), b"0".to_vec()),
            ("Expires".to_owned(), future.clone()),
        ];
        assert!(cached_response_is_stale(
            response_cache_policy(&invalid_then_future).expires_at_unix_ms,
            false
        ));
        let future_then_invalid: Vec<(String, Vec<u8>)> = vec![
            ("Expires".to_owned(), future),
            ("Expires".to_owned(), b"0".to_vec()),
        ];
        assert!(!cached_response_is_stale(
            response_cache_policy(&future_then_invalid).expires_at_unix_ms,
            false
        ));
    }

    /// RFC 9111 1.2.1: delta-seconds is `1*DIGIT`. A leading `+` is not a delta-seconds
    /// value, so `max-age=+600` is an invalid lifetime and the response is stale.
    #[test]
    fn max_age_rejects_a_signed_value() {
        let headers: Vec<(String, Vec<u8>)> =
            vec![("Cache-Control".to_owned(), b"max-age=+600".to_vec())];
        assert!(cached_response_is_stale(
            response_cache_policy(&headers).expires_at_unix_ms,
            false
        ));
    }

    /// RFC 9111 1.2.2: a delta-seconds beyond the largest word saturates, so the lifetime is
    /// the largest representable expiry instead of being dropped.
    #[test]
    fn max_age_saturates_instead_of_dropping_an_overflowing_value() {
        let headers: Vec<(String, Vec<u8>)> = vec![(
            "Cache-Control".to_owned(),
            b"max-age=99999999999999999999".to_vec(),
        )];
        assert_eq!(
            response_cache_policy(&headers).expires_at_unix_ms,
            Some(u64::MAX)
        );
    }

    /// RFC 9111 4.2.3: an `Age` larger than the lifetime makes the response stale. An
    /// overflowing `Age` saturates to the largest age, not to 0.
    #[test]
    fn age_saturates_and_counts_against_the_lifetime() {
        let overflowing: Vec<(String, Vec<u8>)> = vec![
            ("Cache-Control".to_owned(), b"max-age=600".to_vec()),
            ("Age".to_owned(), b"99999999999999999999".to_vec()),
        ];
        assert!(cached_response_is_stale(
            response_cache_policy(&overflowing).expires_at_unix_ms,
            false
        ));
        let signed: Vec<(String, Vec<u8>)> = vec![
            ("Cache-Control".to_owned(), b"max-age=600".to_vec()),
            ("Age".to_owned(), b"+5".to_vec()),
        ];
        // `+5` is not delta-seconds, so it is not counted and the full 600 s remain.
        let before = unix_now_ms();
        let expires_at = response_cache_policy(&signed)
            .expires_at_unix_ms
            .expect("max-age is set");
        assert!(expires_at >= before + 600_000);
    }

    /// A `max-age` without a valid value is not a lifetime, so the response is stale.
    #[test]
    fn invalid_max_age_is_stale() {
        for value in ["max-age=600x", "max-age", "max-age=\"\""] {
            let headers: Vec<(String, Vec<u8>)> =
                vec![("Cache-Control".to_owned(), value.as_bytes().to_vec())];
            assert!(
                cached_response_is_stale(response_cache_policy(&headers).expires_at_unix_ms, false),
                "{value}"
            );
        }
    }

    /// A valid `Date` before 1970 counts as the epoch, so its apparent age is the whole
    /// clock and no `max-age` lifetime remains. Dropping it would grant the full 600 s.
    #[test]
    fn pre_epoch_date_counts_toward_apparent_age() {
        let headers: Vec<(String, Vec<u8>)> = vec![
            ("Cache-Control".to_owned(), b"max-age=600".to_vec()),
            ("Date".to_owned(), b"Wed, 31 Dec 1969 23:59:59 GMT".to_vec()),
        ];
        assert!(cached_response_is_stale(
            response_cache_policy(&headers).expires_at_unix_ms,
            false
        ));
    }

    #[test]
    fn immutable_freshness_uses_the_proved_staleness_decision() {
        let immutable: Vec<(String, Vec<u8>)> =
            vec![("cache-control".to_owned(), b"immutable".to_vec())];
        assert!(!cached_response_is_fresh_immutable_at(0, &immutable, None));
        assert!(!cached_response_is_fresh_immutable_at(
            0,
            &immutable,
            Some(0)
        ));
        assert!(cached_response_is_fresh_immutable_at(
            0,
            &immutable,
            Some(1)
        ));
    }
}
