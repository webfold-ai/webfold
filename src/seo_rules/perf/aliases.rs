//! Alias groups of the performance family. Each group lists one primary code and the codes that
//! report the same check on the same page. See `crate::seo_rules::fold`.

/// (primary code, codes folded into it when both are on one URL).
pub const ALIAS_GROUPS: &[(&str, &[&str])] = &[
    // A document over 300 KB is also over 100 KB: one oversized document, reported once under the
    // scored code.
    ("PERF_PAGE_WEIGHT_LARGE", &["PERF_HTML_OVER_100KB"]),
];
