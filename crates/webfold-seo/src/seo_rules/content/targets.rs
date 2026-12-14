//! Site-wide checks that compare pages with each other or with their canonical targets, using
//! only the pages the crawl observed.

use std::collections::{BTreeMap, HashMap};

use super::{fail, html, text, warn, CONTENT};
use crate::crawl_plan;
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};
use crate::seo_rules::is_ok;

/// Pages listed per finding.
const LIST_CAP: usize = 20;

/// Runs every target check over the crawl.
pub(super) fn run(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    canonical_to_error(inputs, out);
    duplicate_snippet(inputs, out);
}

/// A canonical that points at an observed URL answering 4xx or 5xx. Search engines drop such a
/// canonical, so the page's consolidation fails.
fn canonical_to_error(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    let status: HashMap<String, u16> = inputs
        .pages
        .iter()
        .map(|p| (text::norm_url(&p.url), p.status))
        .collect();
    for page in inputs.pages.iter().filter(|p| is_ok(p)) {
        let Some(target) = canonical_of(page) else {
            continue;
        };
        if target == text::norm_url(&page.url) {
            continue;
        }
        let Some(&code) = status.get(&target) else {
            continue;
        };
        if code >= 400 {
            fail(
                out,
                CONTENT,
                "CONTENT_CANONICAL_TO_ERROR",
                format!("Canonical {target} answered {code}; search engines ignore a canonical that fails"),
                Some(page.url.as_str()),
                true,
            );
        }
    }
}

/// Pages sharing one title and one description, both non-empty. A query-string URL is left out
/// on either side, as RustySEO does.
fn duplicate_snippet(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    let mut groups: BTreeMap<(String, String), Vec<&CrawledPage>> = BTreeMap::new();
    for page in inputs
        .pages
        .iter()
        .filter(|p| is_ok(p) && !p.html.trim().is_empty() && !p.url.contains('?'))
    {
        let title = html::collapse(&page.analysis.title.to_lowercase());
        let description = html::collapse(&page.analysis.meta_description.to_lowercase());
        if title.is_empty() || description.is_empty() {
            continue;
        }
        groups.entry((title, description)).or_default().push(page);
    }
    for group in groups.values().filter(|g| g.len() >= 2).take(LIST_CAP) {
        let urls: Vec<&str> = group.iter().map(|p| p.url.as_str()).collect();
        warn(
            out,
            CONTENT,
            "CONTENT_DUPLICATE_SNIPPET",
            format!(
                "{} pages share one title and one description: {}",
                group.len(),
                urls.join(", ")
            ),
            Some(group[0].url.as_str()),
            false,
        );
    }
}

/// The page's first canonical link, resolved and normalised.
fn canonical_of(page: &CrawledPage) -> Option<String> {
    let raw = page.analysis.canonical.as_deref()?;
    let resolved = crawl_plan::resolve(&page.url, raw)?;
    Some(text::norm_url(&resolved))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{codes, inputs, test_page, test_page_with};
    use super::*;

    #[test]
    fn canonical_to_an_error_page_is_failed() {
        let page = test_page(
            "https://example.com/a",
            "<html><head><title>A page with a title</title><link rel=\"canonical\" href=\"https://example.com/gone\"></head><body><h1>x</h1></body></html>",
        );
        let gone = test_page_with("https://example.com/gone", 404, "", Vec::new());
        let site = inputs("https://example.com/", vec![page, gone]);
        let mut out = Vec::new();
        canonical_to_error(&site, &mut out);
        assert_eq!(
            codes(&out),
            ["CONTENT_CANONICAL_TO_ERROR"].into_iter().collect()
        );
    }

    #[test]
    fn canonical_to_a_live_page_is_not_reported() {
        let page = test_page(
            "https://example.com/a",
            "<html><head><title>A page with a title</title><link rel=\"canonical\" href=\"https://example.com/b\"></head><body><h1>x</h1></body></html>",
        );
        let live = test_page(
            "https://example.com/b",
            "<html><body><h1>x</h1></body></html>",
        );
        let site = inputs("https://example.com/", vec![page, live]);
        let mut out = Vec::new();
        canonical_to_error(&site, &mut out);
        assert!(out.is_empty());
    }

    fn titled(url: &str, title: &str, description: &str) -> CrawledPage {
        test_page(
            url,
            &format!(
                "<html><head><title>{title}</title><meta name=\"description\" content=\"{description}\"></head><body><h1>x</h1></body></html>"
            ),
        )
    }

    #[test]
    fn shared_title_and_description_is_reported_once_per_group() {
        let a = titled(
            "https://example.com/a",
            "Same title here",
            "Same description text",
        );
        let b = titled(
            "https://example.com/b",
            "Same title here",
            "Same description text",
        );
        let c = titled(
            "https://example.com/c",
            "Other title here",
            "Same description text",
        );
        let site = inputs("https://example.com/", vec![a, b, c]);
        let mut out = Vec::new();
        duplicate_snippet(&site, &mut out);
        assert_eq!(out.len(), 1);
        assert!(!out[0].penalized);
    }

    #[test]
    fn query_urls_and_empty_fields_are_left_out() {
        let a = titled(
            "https://example.com/a?x=1",
            "Same title here",
            "Same description text",
        );
        let b = titled(
            "https://example.com/b?x=2",
            "Same title here",
            "Same description text",
        );
        let site = inputs("https://example.com/", vec![a, b]);
        let mut out = Vec::new();
        duplicate_snippet(&site, &mut out);
        assert!(out.is_empty());
    }
}
