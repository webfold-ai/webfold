//! Defect reproductions for the crawl family: the planted snippet alone, with no layout or render
//! facts, plus the control that must stay silent.

use super::site_checks;
use crate::seo_audit::{Finding, SiteInputs};
use crate::seo_probe::linkscan::{Hop, RedirectChain};
use crate::seo_probe::sitemap::SitemapUrlStatus;

use super::tests::{canonical_to, inputs, plain};

const HOME: &str = "<html><head><title>Home page for the site</title><meta name=\"description\" content=\"A description that is long enough to pass the length checks for the home page.\"></head><body><h1>Home</h1><a href=\"/d/canonical-redirect-target.html\">Go</a></body></html>";

fn site_fires(i: &SiteInputs, code: &str) -> bool {
    site_checks(i).iter().any(|f: &Finding| f.code == code)
}

/// A canonical that points at a URL which answers with a 301, traced by the link scan.
fn redirecting_target(start: &str) -> RedirectChain {
    RedirectChain {
        start: start.to_string(),
        hops: vec![Hop {
            url: start.to_string(),
            status: 301,
            location: Some("https://example.com/clean/3.html".to_string()),
            kind: "http",
        }],
        final_url: "https://example.com/clean/3.html".to_string(),
        final_status: 200,
        loop_detected: false,
        error: None,
    }
}

#[test]
fn canonical_to_a_redirecting_url_is_a_canonical_redirect() {
    let target = "https://example.com/redirects/canonical-target.html";
    let mut i = inputs(vec![
        plain("/", HOME),
        canonical_to("/d/canonical-redirect-target.html", target),
    ]);
    i.probes.linkscan.chains = vec![redirecting_target(target)];
    assert!(site_fires(&i, "CRAWL_CANONICAL_REDIRECT"));
}

#[test]
fn self_canonical_with_no_redirect_is_silent() {
    let mut i = inputs(vec![
        plain("/", HOME),
        canonical_to(
            "/d/canonical-redirect-target.html",
            "https://example.com/d/canonical-redirect-target.html",
        ),
    ]);
    i.probes.linkscan.chains = vec![];
    assert!(!site_fires(&i, "CRAWL_CANONICAL_REDIRECT"));
}

#[test]
fn canonical_to_a_non_redirecting_url_is_silent() {
    // A chain that answers without redirecting has no hops and must not count.
    let target = "https://example.com/clean/3.html";
    let mut i = inputs(vec![
        plain("/", HOME),
        canonical_to("/d/canonical-redirect-target.html", target),
    ]);
    i.probes.linkscan.chains = vec![RedirectChain {
        start: target.to_string(),
        hops: vec![],
        final_url: target.to_string(),
        final_status: 200,
        loop_detected: false,
        error: None,
    }];
    assert!(!site_fires(&i, "CRAWL_CANONICAL_REDIRECT"));
}

fn sitemap_with_hidden(robots_meta: Option<&str>) -> SiteInputs {
    let mut i = inputs(vec![plain("/", HOME)]);
    i.sitemap = Some(vec!["https://example.com/hidden.html".to_string()]);
    i.probes.sitemaps.url_status = vec![SitemapUrlStatus {
        url: "https://example.com/hidden.html".to_string(),
        status: 200,
        robots_meta: robots_meta.map(str::to_string),
        ..Default::default()
    }];
    i
}

#[test]
fn sitemap_entry_the_crawl_never_reached_that_is_noindex_is_reported() {
    // /hidden.html is listed but linked from nowhere: only the sitemap probe read it.
    let i = sitemap_with_hidden(Some("noindex"));
    assert!(site_fires(&i, "CRAWL_NOINDEX_IN_SITEMAP"));
}

#[test]
fn sitemap_entry_that_is_indexable_is_silent() {
    let i = sitemap_with_hidden(Some("index, follow"));
    assert!(!site_fires(&i, "CRAWL_NOINDEX_IN_SITEMAP"));
    let none = sitemap_with_hidden(None);
    assert!(!site_fires(&none, "CRAWL_NOINDEX_IN_SITEMAP"));
}
