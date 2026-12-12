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

fn page_fires(path: &str, html_head: &str, code: &str) -> bool {
    let p = super::tests::with_head(path, html_head, "");
    super::page_checks(&inputs(vec![p.clone()]), &p, true)
        .iter()
        .any(|f| f.code == code)
}

#[test]
fn canonical_that_is_not_an_http_url_is_invalid() {
    let bad = "<link rel=\"canonical\" href=\"javascript:void(0)\">";
    assert!(page_fires("/x", bad, "CRAWL_CANONICAL_INVALID"));
    let relative = "<link rel=\"canonical\" href=\"/x\">";
    assert!(!page_fires("/x", relative, "CRAWL_CANONICAL_INVALID"));
}

#[test]
fn canonical_target_that_errors_or_is_gone_is_reported_by_status() {
    let target = "https://example.com/gone.html";
    let mut i = inputs(vec![plain("/", HOME), canonical_to("/d/a.html", target)]);
    i.probes.linkscan.chains = vec![RedirectChain {
        start: target.to_string(),
        hops: vec![],
        final_url: target.to_string(),
        final_status: 404,
        loop_detected: false,
        error: None,
    }];
    assert!(site_fires(&i, "CRAWL_CANONICAL_NOT_FOUND"));
    assert!(site_fires(&i, "CRAWL_CANONICAL_ERROR"));

    let mut ok = inputs(vec![plain("/", HOME), canonical_to("/d/a.html", target)]);
    ok.probes.linkscan.chains = vec![RedirectChain {
        start: target.to_string(),
        hops: vec![],
        final_url: target.to_string(),
        final_status: 200,
        loop_detected: false,
        error: None,
    }];
    assert!(!site_fires(&ok, "CRAWL_CANONICAL_ERROR"));
    assert!(!site_fires(&ok, "CRAWL_CANONICAL_NOT_FOUND"));
}

#[test]
fn start_page_that_cannot_be_fetched_or_fails_is_unreachable() {
    let mut down = inputs(vec![plain("/", HOME)]);
    down.pages[0].status = 0;
    assert!(site_fires(&down, "CRAWL_SITE_UNREACHABLE"));
    let mut server_error = inputs(vec![plain("/", HOME)]);
    server_error.pages[0].status = 503;
    assert!(site_fires(&server_error, "CRAWL_SITE_UNREACHABLE"));
    // Any 4xx answers, so the site is up.
    let mut gone = inputs(vec![plain("/", HOME)]);
    gone.pages[0].status = 404;
    assert!(!site_fires(&gone, "CRAWL_SITE_UNREACHABLE"));
    assert!(!site_fires(
        &inputs(vec![plain("/", HOME)]),
        "CRAWL_SITE_UNREACHABLE"
    ));
}

#[test]
fn nosnippet_in_the_robots_meta_or_header_is_reported() {
    let meta = "<meta name=\"robots\" content=\"index, nosnippet\">";
    assert!(page_fires("/n", meta, "CRAWL_NOSNIPPET"));
    assert!(!page_fires(
        "/n",
        "<meta name=\"robots\" content=\"index, follow\">",
        "CRAWL_NOSNIPPET"
    ));
    let mut header = plain("/h", HOME);
    header.headers = vec![("X-Robots-Tag".to_string(), "nosnippet".to_string())];
    let i = inputs(vec![plain("/", HOME), header.clone()]);
    assert!(super::page_checks(&i, &header, false)
        .iter()
        .any(|f| f.code == "CRAWL_NOSNIPPET"));
}
