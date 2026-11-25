//! Disclosure in the page's own meta tags: a generator tag that names a software version.

use super::markup::{attr, attrs, Doc};
use super::{finding, has_dotted_version, short, MESSAGE_VALUE_CHARS};
use crate::seo::SignalSeverity;
use crate::seo_audit::{CrawledPage, Finding};
use crate::seo_rules::info;

/// A `<meta name="generator">` whose content carries a dotted version (`WordPress 6.2.1`).
/// Heuristic: it names the software and its version to every visitor.
pub(super) fn generator_version_finding(doc: &Doc, url: Option<&str>) -> Option<Finding> {
    let value = doc
        .elems
        .iter()
        .filter(|e| e.name == "meta")
        .find_map(|e| {
            let a = attrs(&e.raw);
            if !attr(&a, "name")?.eq_ignore_ascii_case("generator") {
                return None;
            }
            attr(&a, "content").map(str::to_string)
        })?;
    has_dotted_version(&value).then(|| {
        finding(
            "security",
            "SECURITY_VERSION_DISCLOSURE",
            SignalSeverity::Warn,
            format!(
                "generator meta tag reveals a software version: {}",
                short(&value, MESSAGE_VALUE_CHARS)
            ),
            url,
            true,
        )
    })
}

/// A Google Tag Manager container on the page (`gtm.js` loader or `GTM-XXXX` id). An observation
/// only: a tag manager is a fact about the page, not a defect, so it is never scored.
pub(super) fn tag_manager_observed(page: &CrawledPage) -> Option<Finding> {
    let html = page.html.as_str();
    let loader = html.contains("googletagmanager.com/gtm.js");
    let container = html.match_indices("GTM-").any(|(i, _)| {
        html[i + 4..]
            .bytes()
            .take_while(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            .count()
            >= 4
    });
    (loader || container).then(|| {
        info(
            "security",
            "ANALYTICS_GTM_PRESENT",
            "A Google Tag Manager container is present on this page",
            Some(page.url.as_str()),
        )
    })
}
