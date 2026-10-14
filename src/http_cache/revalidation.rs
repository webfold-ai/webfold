// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.

//! Conditional-request validators (`ETag` / `Last-Modified`) for stale entries,
//! and the merge of a `304 Not Modified` response into the cached headers.

use super::fields::decode_header_value;

/// Builds conditional request headers from a stored entry's validators:
/// `If-None-Match` from `ETag`, `If-Modified-Since` from `Last-Modified`.
/// Returns an empty list when the entry has neither validator.
pub fn validation_headers_from_headers(
    record_headers: &[(String, Vec<u8>)],
) -> Vec<(String, Vec<u8>)> {
    let mut headers = Vec::new();
    if let Some((_, etag)) = record_headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("etag"))
    {
        headers.push(("If-None-Match".to_owned(), etag.clone()));
    }
    if let Some((_, last_modified)) = record_headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("last-modified"))
    {
        headers.push(("If-Modified-Since".to_owned(), last_modified.clone()));
    }
    headers
}

/// Merges 304 response metadata into cached headers while preserving the
/// cached representation body. Hop-by-hop headers and any header named in
/// `Connection` are not promoted into cached metadata.
pub fn merge_not_modified_headers(
    cached_headers: &[(String, Vec<u8>)],
    not_modified_headers: &[(String, Vec<u8>)],
) -> Vec<(String, Vec<u8>)> {
    let mut headers = cached_headers.to_vec();
    let connection_nominated_headers = connection_nominated_header_names(not_modified_headers);
    for (name, value) in not_modified_headers {
        if should_skip_not_modified_header(name, &connection_nominated_headers) {
            continue;
        }
        if let Some(existing) = headers
            .iter_mut()
            .find(|(existing_name, _)| existing_name.eq_ignore_ascii_case(name))
        {
            existing.1 = value.clone();
        } else {
            headers.push((name.clone(), value.clone()));
        }
    }
    headers
}

fn should_skip_not_modified_header(name: &str, connection_nominated_headers: &[String]) -> bool {
    let lower_name = name.to_ascii_lowercase();
    connection_nominated_headers
        .iter()
        .any(|nominated| nominated == &lower_name)
        || matches!(
            lower_name.as_str(),
            "content-length"
                | "connection"
                | "keep-alive"
                | "proxy-authenticate"
                | "proxy-authorization"
                | "te"
                | "trailer"
                | "transfer-encoding"
                | "upgrade"
        )
}

fn connection_nominated_header_names(headers: &[(String, Vec<u8>)]) -> Vec<String> {
    let mut names = Vec::new();
    for (_, raw_value) in headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("connection"))
    {
        let value = decode_header_value(raw_value);
        for token in value.split(',').map(str::trim).filter(|t| !t.is_empty()) {
            names.push(token.to_ascii_lowercase());
        }
    }
    names
}
