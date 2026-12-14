//! Tests for the crawl rules that read the probes (sitemap documents, link scan, URL shapes) and
//! the page directives. Each code has a case that fires and a case that stays silent.

use crate::seo_audit::{LinkTarget, SiteInputs};
use crate::seo_probe::linkscan::{AnchorFact, AssetFact, Hop, InboundFact, RedirectChain};
use crate::seo_probe::net::UrlShapeFact;
use crate::seo_probe::sitemap::{LastmodDriftFact, SitemapDoc, SitemapEntryFact, SitemapUrlStatus};

use super::tests::{clean, findings, fires, headers, inputs, page, plain, with_head, with_robots};

const BASE: &str = "https://example.com";

fn url(path: &str) -> String {
    format!("{BASE}{path}")
}

fn asset(path: &str, status: u16, hops: usize, content_type: Option<&str>) -> AssetFact {
    AssetFact {
        page: url("/"),
        kind: "script",
        url: url(path),
        status,
        final_url: url(path),
        hops,
        content_type: content_type.map(str::to_string),
        content_length: None,
        body_bytes: 0,
        content_encoding: None,
        cache_control: None,
        etag: false,
        last_modified: false,
        same_origin: true,
        ..Default::default()
    }
}

fn chain(start: &str, looped: bool) -> RedirectChain {
    RedirectChain {
        start: url(start),
        hops: vec![Hop {
            url: url(start),
            status: 301,
            location: None,
            kind: "http",
        }],
        final_url: url(start),
        final_status: 301,
        loop_detected: looped,
        error: None,
    }
}

fn inbound(path: &str, total: usize, followed: usize, from_nav_only: bool) -> InboundFact {
    InboundFact {
        url: url(path),
        total,
        followed,
        nofollow: total - followed,
        from_nav_only,
        anchor_texts: Vec::new(),
    }
}

fn anchor(from: &str, to: &str) -> AnchorFact {
    AnchorFact {
        page: url(from),
        href: to.to_string(),
        text: String::new(),
        rel: Vec::new(),
        target: Some(url(to)),
        is_internal: true,
        in_nav: false,
        in_footer: false,
        in_main: true,
        has_onclick: false,
        aria_label: None,
        title: None,
        wraps_image_alt: None,
    }
}

fn doc(path: &str) -> SitemapDoc {
    SitemapDoc {
        url: url(path),
        status: 200,
        parse_ok: true,
        ..Default::default()
    }
}

fn shape(probe: &str, path: &str, status: u16, canonical: Option<&str>) -> UrlShapeFact {
    UrlShapeFact {
        probe: probe.to_string(),
        url: url(path),
        status,
        location: None,
        canonical: canonical.map(str::to_string),
        amp_marker: if probe == "amp_twin" {
            Some(true)
        } else {
            None
        },
        error: None,
    }
}

fn with_assets(facts: Vec<AssetFact>, budget_spent: bool) -> SiteInputs {
    let mut i = clean();
    i.probes.linkscan.assets = facts;
    i.probes.linkscan.budget_exhausted = budget_spent;
    i
}

#[test]
fn redirected_page_is_an_advisory_finding() {
    let mut moved = plain(
        "/old",
        "<html><head><title>Old</title></head><body><h1>x</h1></body></html>",
    );
    moved.final_url = Some(url("/new"));
    let i = inputs(vec![
        plain(
            "/",
            "<html><head><title>Home</title></head><body><h1>Home</h1></body></html>",
        ),
        moved,
    ]);
    let found = findings(&i, "CRAWL_PAGE_REDIRECTED");
    assert_eq!(found.len(), 1);
    assert!(!found[0].penalized);
    assert_eq!(found[0].url.as_deref(), Some(url("/old").as_str()));
    let same = plain(
        "/",
        "<html><head><title>Home</title></head><body><h1>Home</h1></body></html>",
    );
    assert!(!fires(&inputs(vec![same]), "CRAWL_PAGE_REDIRECTED"));
}

#[test]
fn resource_redirect_loop_fails() {
    let mut i = with_assets(
        vec![asset("/loop.js", 301, 2, Some("text/javascript"))],
        false,
    );
    i.probes.linkscan.chains = vec![chain("/loop.js", true)];
    let found = findings(&i, "REDIRECT_RESOURCE_LOOP");
    assert_eq!(found.len(), 1);
    assert!(found[0].penalized);
    assert!(!fires(&i, "REDIRECT_RESOURCE"));
    let mut ok = with_assets(
        vec![asset("/loop.js", 301, 2, Some("text/javascript"))],
        false,
    );
    ok.probes.linkscan.chains = vec![chain("/loop.js", false)];
    assert!(!fires(&ok, "REDIRECT_RESOURCE_LOOP"));
}

#[test]
fn resource_redirect_that_ends_in_an_error_is_broken_not_plain() {
    let i = with_assets(vec![asset("/old.png", 404, 1, Some("image/png"))], false);
    assert!(fires(&i, "REDIRECT_RESOURCE_BROKEN"));
    assert!(!fires(&i, "REDIRECT_RESOURCE"));
    assert!(!fires(&i, "CRAWL_RESOURCE_HTTP_ERROR"));
}

#[test]
fn resource_error_without_redirect_is_an_http_error() {
    let i = with_assets(vec![asset("/gone.css", 404, 0, Some("text/css"))], false);
    assert!(fires(&i, "CRAWL_RESOURCE_HTTP_ERROR"));
    assert!(!fires(&i, "REDIRECT_RESOURCE_BROKEN"));
    let unreachable = with_assets(vec![asset("/down.css", 0, 0, None)], false);
    assert!(fires(&unreachable, "CRAWL_RESOURCE_HTTP_ERROR"));
    let unknown = with_assets(vec![asset("/down.css", 0, 0, None)], true);
    assert!(!fires(&unknown, "CRAWL_RESOURCE_HTTP_ERROR"));
}

#[test]
fn resource_chain_and_single_redirect_are_graded() {
    let chained = with_assets(
        vec![asset("/a.js", 200, 2, Some("application/javascript"))],
        false,
    );
    assert!(fires(&chained, "REDIRECT_RESOURCE_CHAIN"));
    assert!(!fires(&chained, "REDIRECT_RESOURCE"));
    let single = with_assets(vec![asset("/b.js", 200, 1, Some("text/javascript"))], false);
    assert!(fires(&single, "REDIRECT_RESOURCE"));
    assert!(!fires(&single, "REDIRECT_RESOURCE_CHAIN"));
    let direct = with_assets(vec![asset("/c.js", 200, 0, Some("text/javascript"))], false);
    assert!(!fires(&direct, "REDIRECT_RESOURCE"));
}

#[test]
fn resource_media_type_must_match_the_extension() {
    let wrong = with_assets(
        vec![asset("/logo.png", 200, 0, Some("text/html; charset=utf-8"))],
        false,
    );
    let found = findings(&wrong, "TECH_RESOURCE_MEDIA_TYPE");
    assert_eq!(found.len(), 1);
    assert!(!found[0].penalized);
    assert!(fires(
        &with_assets(vec![asset("/a.css", 200, 0, None)], false),
        "TECH_RESOURCE_MEDIA_TYPE"
    ));
    let right = with_assets(
        vec![asset("/a.css", 200, 0, Some("text/css; charset=utf-8"))],
        false,
    );
    assert!(!fires(&right, "TECH_RESOURCE_MEDIA_TYPE"));
}

#[test]
fn uppercase_path_served_without_redirect_is_flagged() {
    let mut i = clean();
    i.probes.net.url_shapes = vec![shape("uppercase_path", "/ABOUT", 200, None)];
    assert!(fires(&i, "REDIRECT_CASE_NORMALIZATION"));
    i.probes.net.url_shapes = vec![shape("uppercase_path", "/ABOUT", 301, None)];
    assert!(!fires(&i, "REDIRECT_CASE_NORMALIZATION"));
}

#[test]
fn amp_twin_must_load_and_point_back() {
    let mut i = clean();
    i.start_url = url("/page");
    i.probes.net.url_shapes = vec![shape("amp_twin", "/amp/page", 200, Some("/page"))];
    assert!(!fires(&i, "TECH_AMP_PAIRING"));
    i.probes.net.url_shapes = vec![shape("amp_twin", "/amp/page", 200, Some("/other"))];
    assert!(fires(&i, "TECH_AMP_PAIRING"));
    i.probes.net.url_shapes = vec![shape("amp_twin", "/amp/page", 404, None)];
    assert!(fires(&i, "TECH_AMP_PAIRING"));
}

#[test]
fn invalid_sitemap_document_fails() {
    let mut i = clean();
    i.probes.sitemaps.documents = vec![SitemapDoc {
        parse_ok: false,
        parse_error: Some("line 3: unexpected end".into()),
        ..doc("/sitemap.xml")
    }];
    let found = findings(&i, "CRAWL_SITEMAP_INVALID");
    assert_eq!(found.len(), 1);
    assert!(found[0].penalized);
    i.probes.sitemaps.documents = vec![doc("/sitemap.xml")];
    assert!(!fires(&i, "CRAWL_SITEMAP_INVALID"));
}

#[test]
fn sitemap_over_fifty_thousand_urls_or_fifty_mebibytes_fails() {
    let mut i = clean();
    i.probes.sitemaps.documents = vec![SitemapDoc {
        url_count: 50_001,
        ..doc("/sitemap.xml")
    }];
    assert!(fires(&i, "CRAWL_SITEMAP_URL_LIMIT"));
    i.probes.sitemaps.documents = vec![SitemapDoc {
        url_count: 50_000,
        ..doc("/sitemap.xml")
    }];
    assert!(!fires(&i, "CRAWL_SITEMAP_URL_LIMIT"));
    i.probes.sitemaps.documents = vec![SitemapDoc {
        bytes: 51 * 1024 * 1024,
        ..doc("/sitemap.xml")
    }];
    assert!(fires(&i, "CRAWL_SITEMAP_SIZE_LIMIT"));
    assert!(!fires(&i, "CRAWL_SITEMAP_INVALID"));
}

#[test]
fn lastmod_values_must_be_valid_and_not_bulk_identical() {
    let mut i = clean();
    i.probes.sitemaps.documents = vec![SitemapDoc {
        entries: vec![SitemapEntryFact {
            loc: url("/a"),
            lastmod: Some("yesterday".into()),
            lastmod_valid: false,
            ..Default::default()
        }],
        ..doc("/sitemap.xml")
    }];
    assert!(fires(&i, "CRAWL_SITEMAP_LASTMOD"));
    i.probes.sitemaps.documents = vec![SitemapDoc {
        lastmod_all_identical: true,
        ..doc("/sitemap.xml")
    }];
    assert!(fires(&i, "CRAWL_SITEMAP_LASTMOD"));
    i.probes.sitemaps.documents = vec![doc("/sitemap.xml")];
    assert!(!fires(&i, "CRAWL_SITEMAP_LASTMOD"));
}

#[test]
fn jsonld_date_drift_of_a_day_or_more_is_flagged() {
    let mut i = clean();
    i.probes.sitemaps.lastmod_drift = vec![LastmodDriftFact {
        url: url("/"),
        sitemap_lastmod: "2024-01-01".into(),
        page_date: "2024-03-01".into(),
        source: "jsonld",
        days_apart: 60,
    }];
    assert!(fires(&i, "CRAWL_SITEMAP_LASTMOD_DRIFT"));
    i.probes.sitemaps.lastmod_drift[0].source = "header";
    assert!(!fires(&i, "CRAWL_SITEMAP_LASTMOD_DRIFT"));
}

#[test]
fn url_listed_by_two_sitemap_files_is_flagged() {
    let mut i = clean();
    i.probes.sitemaps.documents = vec![doc("/a.xml"), doc("/b.xml")];
    i.probes.sitemaps.cross_document_duplicates =
        vec![(url("/a"), vec![url("/a.xml"), url("/b.xml")])];
    let found = findings(&i, "CRAWL_SITEMAP_CROSS_DUPLICATES");
    assert_eq!(found.len(), 1);
    assert!(found[0].penalized);
}

#[test]
fn repeats_across_files_are_not_counted_twice() {
    let mut i = clean();
    i.sitemap = Some(vec![url("/"), url("/"), url("/about")]);
    assert!(fires(&i, "CRAWL_SITEMAP_DUPLICATES"));
    i.probes.sitemaps.documents = vec![doc("/a.xml"), doc("/b.xml")];
    i.probes.sitemaps.cross_document_duplicates =
        vec![(url("/"), vec![url("/a.xml"), url("/b.xml")])];
    assert!(!fires(&i, "CRAWL_SITEMAP_DUPLICATES"));
}

#[test]
fn listed_url_that_fails_or_redirects_is_reported() {
    let mut i = clean();
    i.probes.sitemaps.url_status = vec![SitemapUrlStatus {
        url: url("/gone"),
        status: 404,
        ..Default::default()
    }];
    assert!(fires(&i, "CRAWL_SITEMAP_NON_200"));
    assert!(!fires(&i, "CRAWL_SITEMAP_REDIRECTING"));
    i.probes.sitemaps.url_status = vec![SitemapUrlStatus {
        url: url("/old"),
        status: 301,
        location: Some(url("/new")),
        ..Default::default()
    }];
    assert!(fires(&i, "CRAWL_SITEMAP_REDIRECTING"));
    assert!(!fires(&i, "CRAWL_SITEMAP_NON_200"));
    i.probes.sitemaps.url_status = vec![SitemapUrlStatus {
        url: url("/about"),
        status: 200,
        ..Default::default()
    }];
    assert!(!fires(&i, "CRAWL_SITEMAP_NON_200"));
    assert!(!fires(&i, "CRAWL_SITEMAP_REDIRECTING"));
}

fn scanned(pages: Vec<crate::seo_audit::CrawledPage>) -> SiteInputs {
    let mut i = inputs(pages);
    i.probes.linkscan.anchors = vec![anchor("/", "/about")];
    i
}

#[test]
fn linked_page_outside_the_followed_path_is_isolated() {
    let home = plain(
        "/",
        "<html><head><title>Home</title></head><body><h1>Home</h1></body></html>",
    );
    let lost = plain(
        "/lost",
        "<html><head><title>Lost</title></head><body><h1>Lost</h1></body></html>",
    );
    let mut i = scanned(vec![home, lost]);
    i.probes.linkscan.inbound = vec![inbound("/lost", 1, 1, false)];
    i.probes.linkscan.click_depth = vec![(url("/"), 0)];
    assert!(fires(&i, "CRAWL_ISOLATED_URL"));
    i.probes.linkscan.click_depth = vec![(url("/"), 0), (url("/lost"), 1)];
    assert!(!fires(&i, "CRAWL_ISOLATED_URL"));
    i.probes.linkscan.click_depth = vec![(url("/"), 0)];
    i.probes.linkscan.crawl_capped = true;
    assert!(!fires(&i, "CRAWL_ISOLATED_URL"));
}

#[test]
fn paginated_page_with_only_nofollow_links_is_isolated_and_nav_only_is_orphaned() {
    let home = plain(
        "/",
        "<html><head><title>Home</title></head><body><h1>Home</h1></body></html>",
    );
    let list = plain(
        "/blog?page=2",
        "<html><head><title>Page 2</title></head><body><h1>Page 2</h1></body></html>",
    );
    let mut i = scanned(vec![home, list]);
    i.probes.linkscan.inbound = vec![inbound("/blog?page=2", 1, 0, false)];
    assert!(fires(&i, "CRAWL_PAGINATION_ISOLATED"));
    assert!(!fires(&i, "CRAWL_PAGINATION_ORPHANED"));
    i.probes.linkscan.inbound = vec![inbound("/blog?page=2", 2, 2, true)];
    assert!(fires(&i, "CRAWL_PAGINATION_ORPHANED"));
    assert!(!fires(&i, "CRAWL_PAGINATION_ISOLATED"));
    i.probes.linkscan.inbound = vec![inbound("/blog?page=2", 2, 2, false)];
    assert!(!fires(&i, "CRAWL_PAGINATION_ORPHANED"));
}

#[test]
fn pagination_link_the_page_never_follows_is_reported() {
    let head = "<link rel=\"next\" href=\"/blog?page=2\">";
    let page1 = with_head("/blog?page=1", head, "<a href=\"/about\">About</a>");
    let mut i = scanned(vec![page1]);
    assert!(fires(&i, "CRAWL_PAGINATION_NOT_LINKED"));
    i.probes
        .linkscan
        .anchors
        .push(anchor("/blog?page=1", "/blog?page=2"));
    assert!(!fires(&i, "CRAWL_PAGINATION_NOT_LINKED"));
}

#[test]
fn robots_blocked_link_target_is_reported_as_advisory() {
    let mut i = with_robots(clean(), "User-agent: *\nDisallow: /private/");
    i.link_targets = vec![LinkTarget {
        url: url("/private/x"),
        status: 200,
        hops: 0,
        final_url: url("/private/x"),
        sources: vec![url("/")],
    }];
    let found = findings(&i, "CRAWL_ROBOTS_BLOCKED_LINK");
    assert_eq!(found.len(), 1);
    assert!(!found[0].penalized);
    i.link_targets[0].url = url("/about");
    assert!(!fires(&i, "CRAWL_ROBOTS_BLOCKED_LINK"));
}

#[test]
fn noimageindex_in_meta_or_header_is_reported() {
    let meta = with_head("/", "<meta name=\"robots\" content=\"noimageindex\">", "");
    assert!(fires(&inputs(vec![meta]), "CRAWL_NOIMAGEINDEX"));
    let mut header = plain(
        "/",
        "<html><head><title>Home</title></head><body><h1>Home</h1></body></html>",
    );
    header
        .headers
        .push(("X-Robots-Tag".into(), "noimageindex".into()));
    assert!(fires(&inputs(vec![header]), "CRAWL_NOIMAGEINDEX"));
    let mut other = page("/", 200, "<html></html>");
    other.headers = headers(&[("X-Robots-Tag", "noarchive")]);
    assert!(!fires(&inputs(vec![other]), "CRAWL_NOIMAGEINDEX"));
}
