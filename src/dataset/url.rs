//! The Google Dataset Search URL for a query.
//!
//! Google Dataset Search has no public API, and its results page must not be scraped or driven
//! by a script. This builds the link a person opens in their own browser; webfold never fetches
//! it. What Dataset Search indexes is the schema.org/Dataset markup on publisher pages, which
//! [`super::schema_org`] reads from pages webfold has captured.

pub const GOOGLE_DATASET_SEARCH: &str = "https://datasetsearch.research.google.com/search";

/// `https://datasetsearch.research.google.com/search?query=<percent-encoded query>`.
pub fn google_dataset_search_url(query: &str) -> String {
    let mut out = format!("{GOOGLE_DATASET_SEARCH}?query=");
    for b in query.trim().bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_the_query() {
        assert_eq!(
            google_dataset_search_url("  covid-19 & vaccines é "),
            "https://datasetsearch.research.google.com/search?query=covid-19%20%26%20vaccines%20%C3%A9"
        );
        assert_eq!(
            google_dataset_search_url(""),
            "https://datasetsearch.research.google.com/search?query="
        );
    }
}
