//! Header values for transport's checked `HeaderValue`.
//!
//! transport 0.5 validates a header value when it is constructed and no longer
//! implements `From<&str>`. One helper keeps the call sites readable: a value is
//! parsed, and an invalid one becomes an empty value rather than a panic in the
//! middle of a fetch.

use transport::http_types::HeaderValue;

/// A header value from a runtime string; invalid input yields an empty value.
pub fn header_value(value: &str) -> HeaderValue {
    value
        .parse()
        .unwrap_or_else(|_| HeaderValue::from_static(""))
}
