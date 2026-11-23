//! Alias groups of the crawl family: robots and canonical signals, redirects, hreflang return
//! links. See `crate::seo_rules::fold`.

/// (primary code, codes folded into it when both are on one URL).
pub const ALIAS_GROUPS: &[(&str, &[&str])] = &[
    ("NOINDEX", &["CORE_ROBOTS_META", "CRAWL_HEADER_NOINDEX"]),
    ("CORE_CANONICAL_EXTERNAL", &["CANONICAL_CROSS_HOST"]),
    ("I18N_HREFLANG_NO_RETURN", &["CRAWL_HREFLANG_RECIPROCITY"]),
    ("REDIRECT_META_REFRESH", &["A11Y_SQ_META_REFRESH"]),
];
