//! Alias groups of the links family: the mobile layout checks. See `crate::seo_rules::fold`.

/// (primary code, codes folded into it when both are on one URL).
pub const ALIAS_GROUPS: &[(&str, &[&str])] =
    &[("MOBILE_TAP_TARGET_SMALL", &["A11Y_TAP_TARGETS_SMALL"])];
