//! Markup fallback for invalid `autocomplete` tokens. It runs only when the engine did not run on
//! the page; otherwise the engine's identify-input-purpose rule reports the same defect.

use super::html::parse;
use super::wcag::capped;
use crate::a11y::is_valid_autocomplete;
use crate::seo::SignalSeverity;
use crate::seo_audit::{CrawledPage, Finding};
use crate::seo_rules::finding;

pub(super) fn fallback(page: &CrawledPage) -> Vec<Finding> {
    let doc = parse(&page.html);
    let mut found = Vec::new();
    for i in doc.all() {
        let tag = doc.tag(i);
        if !matches!(tag, "input" | "select" | "textarea") {
            continue;
        }
        let Some(value) = doc.attr(i, "autocomplete") else {
            continue;
        };
        if value.trim().is_empty() || is_valid_autocomplete(value) {
            continue;
        }
        found.push(finding(
            "accessibility",
            "A11Y_WCAG_IDENTIFY_INPUT_PURPOSE",
            SignalSeverity::Warn,
            format!(
                "WCAG 1.3.5 Level AA (identify-input-purpose, deterministic): <{tag}> has invalid autocomplete=\"{value}\". Markup fallback: webfold's style and layout facts were not collected for this page."
            ),
            Some(&page.url),
            true,
        ));
    }
    capped(found)
}
