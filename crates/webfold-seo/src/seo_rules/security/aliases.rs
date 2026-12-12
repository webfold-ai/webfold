//! Alias groups of the security family. See `crate::seo_rules::fold`.

/// (primary code, codes folded into it when both are on one URL).
pub const ALIAS_GROUPS: &[(&str, &[&str])] =
    &[("SECURITY_PASSWORD_FORM_GET", &["TECH_FORM_GET_PASSWORD"])];
