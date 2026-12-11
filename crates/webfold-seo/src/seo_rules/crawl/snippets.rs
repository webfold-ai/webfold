//! Per-page robots directives about how the page appears in results: `noimageindex`, read from the
//! robots meta tag and from any X-Robots-Tag header.

use crate::seo::SignalSeverity;
use crate::seo_audit::{CrawledPage, Finding};

use super::push;

/// Whether the robots meta tag or an X-Robots-Tag header carries the directive.
fn carries(page: &CrawledPage, directive: &str) -> bool {
    let meta = page.analysis.robots.as_deref().unwrap_or("");
    let header = page
        .headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("x-robots-tag"))
        .map(|(_, v)| v.as_str());
    std::iter::once(meta)
        .chain(header)
        .flat_map(|text| text.split(|c: char| matches!(c, ',' | ';' | ' ' | ':')))
        .any(|token| token.trim().eq_ignore_ascii_case(directive))
}

pub(super) fn page_checks(page: &CrawledPage, out: &mut Vec<Finding>) {
    if carries(page, "noimageindex") {
        push(
            out,
            "CRAWL_NOIMAGEINDEX",
            SignalSeverity::Warn,
            false,
            Some(&page.url),
            "The page asks search engines not to index its images (noimageindex)".to_string(),
        );
    }
}
