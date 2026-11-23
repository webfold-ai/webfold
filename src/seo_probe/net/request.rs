//! Request budget, the one backend fetch wrapper every probe uses, and body analysis shared by
//! the user-agent and AMP probes.

use crate::fetch::{FetchOptions, FetchResponse};
use crate::html_extract::{render, to_blocks};
use crate::seo;
use crate::seo_probe::ProbeCx;
use sha2::{Digest, Sha256};

/// Most requests one collection may make, across every probe.
pub(super) const REQUEST_BUDGET: usize = 120;
/// Deadline for an ordinary probe request.
pub(super) const TIMEOUT_MS: u64 = 15_000;
/// Deadline for the one archive lookup.
pub(super) const WAYBACK_TIMEOUT_MS: u64 = 10_000;

/// Counts requests against `REQUEST_BUDGET`. A refused request is counted in `refused`, so the
/// caller can report how many probes were skipped.
#[derive(Debug, Default)]
pub(super) struct Budget {
    used: usize,
    refused: usize,
}

impl Budget {
    /// Spends one request. False once the budget is spent.
    pub(super) fn take(&mut self) -> bool {
        if self.used >= REQUEST_BUDGET {
            self.refused += 1;
            return false;
        }
        self.used += 1;
        true
    }

    pub(super) fn used(&self) -> usize {
        self.used
    }

    pub(super) fn refused(&self) -> usize {
        self.refused
    }
}

/// Options for one probe request: redirects followed or not, the deadline, and a fresh read
/// (the response cache is bypassed so an encoding probe never sees another request's bytes).
pub(super) fn options(follow_redirects: bool, timeout_ms: u64) -> FetchOptions {
    FetchOptions {
        follow_redirects,
        max_redirects: if follow_redirects { 5 } else { 0 },
        timeout_ms,
        rate_limit_ms: 0,
        cache_disabled: true,
        ..Default::default()
    }
}

/// One request through `cx.backend`, charged to `budget`. Errors are returned as text for the
/// fact's `error` field; a refused request says the budget was spent.
pub(super) fn get(
    cx: &ProbeCx<'_>,
    budget: &mut Budget,
    url: &str,
    opts: &FetchOptions,
) -> Result<FetchResponse, String> {
    if !budget.take() {
        return Err("request budget exhausted".to_string());
    }
    cx.rt.block_on(cx.backend.fetch(url, opts))
}

/// Case-insensitive lookup of a response header; the first value wins.
pub(super) fn header(headers: &[(String, String)], name: &str) -> Option<String> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.clone())
}

/// The headers named in `names` (compared case-insensitively), lowercased, in response order.
pub(super) fn keep_headers(headers: &[(String, String)], names: &[&str]) -> Vec<(String, String)> {
    headers
        .iter()
        .filter(|(k, _)| names.iter().any(|n| k.eq_ignore_ascii_case(n)))
        .map(|(k, v)| (k.to_ascii_lowercase(), v.clone()))
        .collect()
}

/// The first `max` bytes of `text`, cut back to a character boundary.
pub(super) fn prefix(text: &str, max: usize) -> String {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

/// What the collector reads from one HTML body.
#[derive(Debug, Clone, Default)]
pub(super) struct BodyFacts {
    pub title: String,
    pub canonical: Option<String>,
    pub robots_meta: Option<String>,
    pub word_count: usize,
    pub link_count: usize,
    /// SHA-256 hex of the rendered visible text (the `html_extract` markdown of the body).
    pub text_hash: String,
    /// The `@type` values of the body's JSON-LD blocks, deduplicated in first-seen order.
    pub jsonld_types: Vec<String>,
}

/// Most distinct JSON-LD `@type` names kept per body.
const JSONLD_TYPE_CAP: usize = 200;

/// Analyses an HTML body the way the audit's own crawl does: the markdown render feeds
/// `seo::analyze`, and the visible text is hashed for cross-agent comparison.
pub(super) fn analyse_body(url: &str, html: &str) -> BodyFacts {
    let blocks = to_blocks(html, url);
    let (markdown, _, _) = render(&blocks, None, 1);
    let analysis = seo::analyze(url, url, &markdown, html);
    let digest = Sha256::digest(markdown.as_bytes());
    BodyFacts {
        title: analysis.title,
        canonical: analysis.canonical,
        robots_meta: analysis.robots,
        word_count: analysis.word_count,
        link_count: analysis.internal_links + analysis.external_links,
        text_hash: digest.iter().map(|b| format!("{b:02x}")).collect(),
        jsonld_types: jsonld_type_names(html),
    }
}

/// The `@type` values found anywhere in the JSON-LD blocks of `html`, in first-seen order. A block
/// that does not parse, or is over the size bound, contributes nothing.
pub(super) fn jsonld_type_names(html: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for block in crate::dataset::markup::jsonld_blocks(html)
        .into_iter()
        .flatten()
    {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&block) {
            collect_types(&value, &mut names);
        }
    }
    names
}

/// Walks a JSON value and pushes each `@type` string (or string inside a `@type` array).
fn collect_types(value: &serde_json::Value, names: &mut Vec<String>) {
    match value {
        serde_json::Value::Object(map) => {
            if let Some(ty) = map.get("@type") {
                let found: Vec<&str> = match ty {
                    serde_json::Value::String(s) => vec![s.as_str()],
                    serde_json::Value::Array(items) => {
                        items.iter().filter_map(|v| v.as_str()).collect()
                    }
                    _ => Vec::new(),
                };
                for name in found {
                    if names.len() < JSONLD_TYPE_CAP && !names.iter().any(|n| n == name) {
                        names.push(name.to_string());
                    }
                }
            }
            for child in map.values() {
                collect_types(child, names);
            }
        }
        serde_json::Value::Array(items) => {
            for child in items {
                collect_types(child, names);
            }
        }
        _ => {}
    }
}

/// Whether a body parses as JSON. Bodies over `MAX_JSON_BYTES` are not parsed and report false.
pub(super) fn parses_as_json(body: &[u8]) -> bool {
    parse_json(body).is_some()
}

/// The parsed JSON value of a body, under the same size bound as `parses_as_json`.
pub(super) fn parse_json(body: &[u8]) -> Option<serde_json::Value> {
    const MAX_JSON_BYTES: usize = 1024 * 1024;
    if body.len() > MAX_JSON_BYTES {
        return None;
    }
    serde_json::from_slice(body).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_stops_at_the_cap_and_counts_refusals() {
        let mut budget = Budget::default();
        let granted = (0..REQUEST_BUDGET + 50).filter(|_| budget.take()).count();
        assert_eq!(granted, REQUEST_BUDGET);
        assert_eq!(budget.used(), REQUEST_BUDGET);
        assert_eq!(budget.refused(), 50);
    }

    #[test]
    fn prefix_respects_character_boundaries() {
        assert_eq!(prefix("ab\u{00e9}cd", 3), "ab");
        assert_eq!(prefix("abc", 10), "abc");
    }

    #[test]
    fn json_parse_is_bounded() {
        assert!(parses_as_json(br#"{"name":"x"}"#));
        assert!(!parses_as_json(b"<html>"));
        // Valid JSON, but larger than the parse bound, so it is not parsed.
        let mut big = b"[".to_vec();
        for _ in 0..600_000 {
            big.extend_from_slice(b"0,");
        }
        big.extend_from_slice(b"0]");
        assert!(big.len() > 1024 * 1024);
        assert!(!parses_as_json(&big));
    }
}
