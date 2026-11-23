//! Disclosure in the page's own meta tags: a generator tag that names a software version.

use super::markup::{attr, attrs, Doc};
use super::{finding, has_dotted_version, short, MESSAGE_VALUE_CHARS};
use crate::seo::SignalSeverity;
use crate::seo_audit::Finding;

/// A `<meta name="generator">` whose content carries a dotted version (`WordPress 6.2.1`).
/// Heuristic: it names the software and its version to every visitor.
pub(super) fn generator_version_finding(doc: &Doc, url: Option<&str>) -> Option<Finding> {
    let value = doc.elems.iter().filter(|e| e.name == "meta").find_map(|e| {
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
