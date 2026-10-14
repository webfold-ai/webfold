// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.

//! Cache storage and freshness policy derived from HTTP request and response
//! headers (RFC 9111 subset), as enforced by moli's conservative disk cache.

use url::Url;

use super::date::parse_http_date_unix_ms;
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
                } else if directive_name.eq_ignore_ascii_case("max-age") {
                    if let Some(seconds) = directive_value.and_then(|raw| raw.parse::<u64>().ok()) {
                        max_age_seconds = Some(seconds);
                    }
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
        } else if name.eq_ignore_ascii_case("expires") {
            if let Some(ms) = parse_http_date_unix_ms(&value) {
                expires_header_unix_ms = Some(ms);
            }
        } else if name.eq_ignore_ascii_case("date") {
            if let Some(ms) = parse_http_date_unix_ms(&value) {
                date_unix_ms = Some(ms);
            }
        } else if name.eq_ignore_ascii_case("age") {
            if let Ok(seconds) = value.trim().parse::<u64>() {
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
    if force_validate {
        return true;
    }
    expires_at_unix_ms.is_none_or(|expires_at| now_ms >= expires_at)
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
    expires_at_unix_ms.is_some_and(|expires_at| now_ms < expires_at)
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
    if let Some(max_age_seconds) = max_age_seconds {
        let apparent_age_ms = date_unix_ms
            .map(|date_ms| now_ms.saturating_sub(date_ms))
            .unwrap_or_default();
        let response_age_ms = apparent_age_ms.max(age_seconds.saturating_mul(1000));
        let freshness_ms = max_age_seconds
            .saturating_mul(1000)
            .saturating_sub(response_age_ms);
        return Some(now_ms.saturating_add(freshness_ms));
    }
    expires_header_unix_ms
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

    #[test]
    fn cache_freshness_uses_expires_when_max_age_is_absent() {
        assert_eq!(
            cache_expires_at_unix_ms(100_000, None, Some(150_000), Some(90_000), 20),
            Some(150_000)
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

        assert_eq!(response_cache_policy(&headers).expires_at_unix_ms, None);
    }

    #[test]
    fn obsolete_expires_in_the_past_makes_the_entry_stale() {
        // RFC 850 and asctime Expires are read, not dropped: a past date is stale.
        for expires in ["Sunday, 06-Nov-94 08:49:37 GMT", "Sun Nov  6 08:49:37 1994"] {
            let headers: Vec<(String, Vec<u8>)> =
                vec![("Expires".to_owned(), expires.as_bytes().to_vec())];
            let policy = response_cache_policy(&headers);
            assert!(policy.store, "{expires}");
            assert_eq!(
                policy.expires_at_unix_ms,
                Some(784_111_777_000),
                "{expires}"
            );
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
        // Expires in the past: stored, but already stale.
        let policy = response_cache_policy(&headers);
        assert!(policy.store);
        assert_eq!(policy.expires_at_unix_ms, Some(784_111_777_000));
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
}
