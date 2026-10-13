// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.

//! `Vary` handling: which request headers an entry depends on, and whether a
//! later request still matches the values captured when the entry was stored.
//! `response_vary_header_names` is ported from moli. `vary_headers_for_request`
//! and `request_matches_vary` are not in moli's source; they supply the
//! request-side half that moli leaves to its caller.

use std::collections::HashSet;

use super::fields::decode_header_value;
use super::metadata::HttpCacheVaryHeader;

/// Parses all Vary response header fields into normalized (lowercase) names,
/// de-duplicated in first-seen order.
///
/// Returns `None` for `Vary: *`, which cannot be matched and so must not be stored.
pub fn response_vary_header_names(headers: &[(String, Vec<u8>)]) -> Option<Vec<String>> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (_, raw_value) in headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("vary"))
    {
        let value = decode_header_value(raw_value);
        for raw_name in value
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
        {
            if raw_name == "*" {
                return None;
            }
            let normalized_name = raw_name.to_ascii_lowercase();
            if seen.insert(normalized_name.clone()) {
                out.push(normalized_name);
            }
        }
    }
    Some(out)
}

/// Captures the request's value for each Vary field name, to store with the entry.
/// A field the request does not send is recorded as `None`.
pub fn vary_headers_for_request(
    vary_names: &[String],
    request_headers: &[(String, String)],
) -> Vec<HttpCacheVaryHeader> {
    vary_names
        .iter()
        .map(|name| HttpCacheVaryHeader {
            name: name.clone(),
            value: joined_request_value(name, request_headers),
        })
        .collect()
}

/// True when the request carries the same value for every stored Vary field.
/// Comparison is exact, which is conservative: a semantically equal value that
/// differs in bytes is treated as a different variant.
pub fn request_matches_vary(
    stored: &[HttpCacheVaryHeader],
    request_headers: &[(String, String)],
) -> bool {
    stored
        .iter()
        .all(|vary| joined_request_value(&vary.name, request_headers) == vary.value)
}

/// Joins repeated request header fields with `", "`, as RFC 9110 combines them.
fn joined_request_value(name: &str, request_headers: &[(String, String)]) -> Option<String> {
    let values: Vec<&str> = request_headers
        .iter()
        .filter(|(header_name, _)| header_name.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.trim())
        .collect();
    if values.is_empty() {
        None
    } else {
        Some(values.join(", "))
    }
}
