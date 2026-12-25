//! Alias groups of the content family: the page-head checks (title, description, H1, canonical,
//! favicon, viewport, social tags). See `crate::seo_rules::fold`.

/// (primary code, codes folded into it when both are on one URL).
pub const ALIAS_GROUPS: &[(&str, &[&str])] = &[
    ("MISSING_TITLE", &["CORE_TITLE_PRESENT"]),
    ("MISSING_DESC", &["CORE_DESCRIPTION_PRESENT"]),
    ("CORE_H1_PRESENT", &["MISSING_H1"]),
    ("CORE_H1_SINGLE", &["MULTIPLE_H1"]),
    ("CORE_TITLE_LENGTH", &["TITLE_TOO_LONG"]),
    ("CORE_DESCRIPTION_LENGTH", &["DESC_TOO_LONG"]),
    ("NO_CANONICAL", &["CORE_CANONICAL_PRESENT"]),
    ("CORE_FAVICON_PRESENT", &["FAVICON_MISSING"]),
    ("MOBILE_VIEWPORT_MISSING", &["CORE_VIEWPORT_PRESENT"]),
    ("SOCIAL_TWITTER_CARD", &["TWITTER_CARD_MISSING"]),
    ("OG_TITLE_MISSING", &["SOCIAL_OG_TITLE"]),
    ("SOCIAL_OG_DESCRIPTION", &["OG_DESCRIPTION_MISSING"]),
    ("SOCIAL_OG_IMAGE", &["OG_IMAGE_MISSING"]),
    // The snippet restriction an answer engine honours folds with the search engines' own
    // finding: same directives, same page (Orca item 898).
    ("CORE_NOSNIPPET", &["AEO_SNIPPET_RESTRICTED"]),
];
