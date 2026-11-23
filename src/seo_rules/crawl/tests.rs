//! Tests for the crawl family. Every implemented rule has a case that fires and a case that does
//! not. `clean_site_has_no_findings` is the control: a site with nothing wrong must stay silent.

use crate::crawl_plan::{normalize, Robots};
use crate::seo::{analyze, SignalSeverity};
use crate::seo_audit::{CrawledPage, Finding, LinkTarget, SiteInputs};
use crate::seo_rules::{AssetKind, AssetProbe, Probe, Probes};

use super::graph::pagination;
use super::{path_and_query, sample};

const BASE: &str = "https://example.com";

pub(super) fn headers(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

pub(super) fn page(path: &str, status: u16, html: &str) -> CrawledPage {
    let url = format!("{BASE}{path}");
    CrawledPage {
        final_url: None,
        analysis: analyze(&url, &url, "", html),
        url,
        status,
        html: html.to_string(),
        headers: headers(&[("content-type", "text/html; charset=utf-8")]),
        fetch_ms: 20,
        ..Default::default()
    }
}

pub(super) fn plain(path: &str, html: &str) -> CrawledPage {
    page(path, 200, html)
}

/// A page with the given `<head>` extras and body markup.
pub(super) fn with_head(path: &str, head: &str, body: &str) -> CrawledPage {
    plain(
        path,
        &format!("<html><head>{head}<title>Page</title></head><body><h1>Heading</h1>{body}</body></html>"),
    )
}

pub(super) fn canonical_to(path: &str, target: &str) -> CrawledPage {
    with_head(
        path,
        &format!("<link rel=\"canonical\" href=\"{target}\">"),
        "",
    )
}

pub(super) fn inputs(pages: Vec<CrawledPage>) -> SiteInputs {
    SiteInputs {
        start_url: format!("{BASE}/"),
        pages,
        ..Default::default()
    }
}

pub(super) fn with_robots(mut i: SiteInputs, robots: &str) -> SiteInputs {
    i.robots_txt = Some(robots.to_string());
    i
}

pub(super) fn with_sitemap(mut i: SiteInputs, urls: &[&str]) -> SiteInputs {
    i.sitemap = Some(urls.iter().map(|u| u.to_string()).collect());
    i
}

pub(super) fn probe(url: &str, status: u16, hdrs: &[(&str, &str)], body: &str) -> Probe {
    Probe {
        url: url.to_string(),
        status,
        headers: headers(hdrs),
        body: body.to_string(),
    }
}

/// Every finding the crawl family produces for the audit inputs.
pub(super) fn run(i: &SiteInputs) -> Vec<Finding> {
    let mut out = Vec::new();
    for (n, p) in i.pages.iter().enumerate() {
        out.extend(super::page_checks(i, p, n == 0));
    }
    out.extend(super::site_checks(i));
    out
}

pub(super) fn findings(i: &SiteInputs, code: &str) -> Vec<Finding> {
    run(i).into_iter().filter(|f| f.code == code).collect()
}

pub(super) fn fires(i: &SiteInputs, code: &str) -> bool {
    !findings(i, code).is_empty()
}

/// A small, correct site: two pages that link to each other, a robots.txt and a full sitemap.
pub(super) fn clean() -> SiteInputs {
    let home = "<html><head><title>Home page</title><meta name=\"description\" content=\"x\"></head><body><h1>Home</h1><a href=\"/about\">About</a></body></html>";
    let about = "<html><head><title>About page</title></head><body><h1>About</h1><a href=\"/\">Home</a></body></html>";
    let i = inputs(vec![plain("/", home), plain("/about", about)]);
    let i = with_robots(
        i,
        "User-agent: *\nAllow: /\nSitemap: https://example.com/sitemap.xml",
    );
    with_sitemap(i, &["https://example.com/", "https://example.com/about"])
}

#[test]
fn clean_site_has_no_findings() {
    let found = run(&clean());
    assert!(
        found.is_empty(),
        "unexpected findings: {:?}",
        found.iter().map(|f| f.code).collect::<Vec<_>>()
    );
}

#[test]
fn html_size_warns_at_one_mb_and_fails_at_two() {
    let body = |n: usize| format!("<html><body>{}</body></html>", "a".repeat(n));
    let warn = findings(
        &inputs(vec![plain("/", &body(1_100_000))]),
        "CRAWL_HTML_SIZE",
    );
    assert_eq!(warn.len(), 1);
    assert_eq!(warn[0].severity, SignalSeverity::Warn);
    let fail = findings(
        &inputs(vec![plain("/", &body(2_100_000))]),
        "CRAWL_HTML_SIZE",
    );
    assert_eq!(fail[0].severity, SignalSeverity::Fail);
    assert!(!fires(
        &inputs(vec![plain("/", "<html></html>")]),
        "CRAWL_HTML_SIZE"
    ));
}

#[test]
fn pdf_size_reads_content_length_over_ten_mb() {
    let mut pdf = page("/guide.pdf", 200, "%PDF-1.4");
    pdf.headers = headers(&[
        ("content-type", "application/pdf"),
        ("content-length", "11534336"),
    ]);
    assert!(fires(&inputs(vec![pdf]), "CRAWL_PDF_SIZE"));
    let mut small = page("/guide.pdf", 200, "%PDF-1.4");
    small.headers = headers(&[
        ("content-type", "application/pdf"),
        ("content-length", "1048576"),
    ]);
    assert!(!fires(&inputs(vec![small]), "CRAWL_PDF_SIZE"));
}

#[test]
fn content_type_fires_when_missing_or_body_is_json() {
    let mut missing = plain("/", "<html><body>x</body></html>");
    missing.headers.clear();
    assert!(fires(&inputs(vec![missing]), "TECH_CONTENT_TYPE"));
    let json = plain("/", "{\"ok\": true}");
    assert!(fires(&inputs(vec![json]), "TECH_CONTENT_TYPE"));
    assert!(!fires(
        &inputs(vec![plain("/", "<html><body>x</body></html>")]),
        "TECH_CONTENT_TYPE"
    ));
}

#[test]
fn empty_html_fires_on_an_empty_200_body() {
    assert!(fires(&inputs(vec![plain("/", "   ")]), "TECH_EMPTY_HTML"));
    assert!(!fires(
        &inputs(vec![plain("/", "<html></html>")]),
        "TECH_EMPTY_HTML"
    ));
}

#[test]
fn form_get_password_fires_only_for_get_with_a_password() {
    let get_pw = plain(
        "/",
        "<form action=\"/login\"><input type=\"password\" name=\"p\"></form>",
    );
    assert!(fires(&inputs(vec![get_pw]), "TECH_FORM_GET_PASSWORD"));
    let post_pw = plain(
        "/",
        "<form method=\"post\" action=\"/login\"><input type=\"password\"></form>",
    );
    assert!(!fires(&inputs(vec![post_pw]), "TECH_FORM_GET_PASSWORD"));
    let search = plain("/", "<form action=\"/search\"><input name=\"q\"></form>");
    assert!(!fires(&inputs(vec![search]), "TECH_FORM_GET_PASSWORD"));
}

#[test]
fn duplicate_gtm_and_ga_fire_on_two_ids() {
    let gtm = plain("/", "<script>GTM-ABCD12 GTM-WXYZ99</script>");
    assert!(fires(&inputs(vec![gtm]), "TECH_DUPLICATE_GTM"));
    let one_gtm = plain("/", "<script>GTM-ABCD12 GTM-ABCD12</script>");
    assert!(!fires(&inputs(vec![one_gtm]), "TECH_DUPLICATE_GTM"));
    let ga = plain(
        "/",
        "<script>gtag('config','G-ABC123XYZ'); gtag('config','G-QQQ999AAA');</script>",
    );
    assert!(fires(&inputs(vec![ga]), "TECH_DUPLICATE_GA"));
    let one_ga = plain("/", "<script>gtag('config','G-ABC123XYZ');</script>");
    assert!(!fires(&inputs(vec![one_ga]), "TECH_DUPLICATE_GA"));
}

#[test]
fn consent_mode_needs_a_consent_update_next_to_a_gtag_call() {
    let no_update = plain("/", "<script>gtag('config','G-ABC123XYZ');</script>");
    assert!(fires(&inputs(vec![no_update]), "TECH_CONSENT_MODE"));
    let updated = plain(
        "/",
        "<script>gtag('consent','default',{}); gtag('consent','update',{});</script>",
    );
    assert!(!fires(&inputs(vec![updated]), "TECH_CONSENT_MODE"));
    let no_tag = plain("/", "<p>no tags here</p>");
    assert!(!fires(&inputs(vec![no_tag]), "TECH_CONSENT_MODE"));
}

#[test]
fn soft_404_fires_on_a_200_titled_not_found() {
    let soft = plain(
        "/gone",
        "<html><head><title>Page Not Found</title></head><body><h1>Oops</h1></body></html>",
    );
    assert!(fires(&inputs(vec![soft]), "TECH_SOFT_404"));
    assert!(!fires(
        &inputs(vec![with_head("/about", "", "")]),
        "TECH_SOFT_404"
    ));
}

#[test]
fn meta_refresh_is_a_redirect() {
    let refresh = plain(
        "/",
        "<html><head><meta http-equiv=\"refresh\" content=\"0; url=/new\"></head><body></body></html>",
    );
    assert!(fires(&inputs(vec![refresh]), "REDIRECT_META_REFRESH"));
    let viewport = plain(
        "/",
        "<html><head><meta name=\"viewport\" content=\"w\"></head><body></body></html>",
    );
    assert!(!fires(&inputs(vec![viewport]), "REDIRECT_META_REFRESH"));
}

#[test]
fn http_refresh_header_is_a_redirect() {
    let mut p = plain("/", "<html><body>x</body></html>");
    p.headers
        .push(("Refresh".to_string(), "0; url=/x".to_string()));
    assert!(fires(&inputs(vec![p]), "REDIRECT_HTTP_REFRESH"));
    assert!(!fires(
        &inputs(vec![plain("/", "<html></html>")]),
        "REDIRECT_HTTP_REFRESH"
    ));
}

#[test]
fn javascript_redirect_needs_a_location_assignment_in_a_script() {
    let assign = plain("/", "<script>window.location.href = \"/new\";</script>");
    assert!(fires(&inputs(vec![assign]), "REDIRECT_JAVASCRIPT"));
    let compare = plain(
        "/",
        "<script>if (location.href == \"/a\") { run(); }</script>",
    );
    assert!(!fires(&inputs(vec![compare]), "REDIRECT_JAVASCRIPT"));
    let click = plain("/", "<button onclick=\"window.location='/x'\">Go</button>");
    assert!(!fires(&inputs(vec![click]), "REDIRECT_JAVASCRIPT"));
}

#[test]
fn url_structure_flags_uppercase_and_underscores() {
    assert!(fires(
        &inputs(vec![plain("/Blog_Post", "<html></html>")]),
        "TECH_URL_STRUCTURE"
    ));
    assert!(!fires(
        &inputs(vec![plain("/blog-post", "<html></html>")]),
        "TECH_URL_STRUCTURE"
    ));
}

#[test]
fn header_noindex_is_reported_without_penalty() {
    let mut p = plain("/", "<html></html>");
    p.headers
        .push(("X-Robots-Tag".to_string(), "noindex".to_string()));
    let found = findings(&inputs(vec![p]), "CRAWL_HEADER_NOINDEX");
    assert_eq!(found.len(), 1);
    assert!(!found[0].penalized);
    let mut agent = plain("/", "<html></html>");
    agent
        .headers
        .push(("x-robots-tag".to_string(), "googlebot: noindex".to_string()));
    assert!(fires(&inputs(vec![agent]), "CRAWL_HEADER_NOINDEX"));
    assert!(!fires(
        &inputs(vec![plain("/", "<html></html>")]),
        "CRAWL_HEADER_NOINDEX"
    ));
}

#[test]
fn rich_schema_on_a_noindex_page_conflicts() {
    let schema = "<script type=\"application/ld+json\">{\"@context\":\"https://schema.org\",\"@type\":\"Product\",\"name\":\"x\"}</script>";
    let conflict = with_head(
        "/p",
        &format!("{schema}<meta name=\"robots\" content=\"noindex\">"),
        "",
    );
    assert!(fires(
        &inputs(vec![conflict]),
        "CRAWL_SCHEMA_NOINDEX_CONFLICT"
    ));
    let indexable = with_head("/p", schema, "");
    assert!(!fires(
        &inputs(vec![indexable]),
        "CRAWL_SCHEMA_NOINDEX_CONFLICT"
    ));
}

#[test]
fn canonical_on_http_from_an_https_page_is_flagged() {
    let bad = canonical_to("/p", "http://example.com/p");
    assert!(fires(&inputs(vec![bad]), "CRAWL_CANONICAL_PROTOCOL"));
    assert!(!fires(
        &inputs(vec![canonical_to("/p", "https://example.com/p")]),
        "CRAWL_CANONICAL_PROTOCOL"
    ));
}

#[test]
fn canonical_to_a_redirect_or_tracking_path_is_flagged() {
    assert!(fires(
        &inputs(vec![canonical_to("/p", "/go/offer")]),
        "CRAWL_CANONICAL_REDIRECT_LIKE"
    ));
    assert!(!fires(
        &inputs(vec![canonical_to("/p", "/offer")]),
        "CRAWL_CANONICAL_REDIRECT_LIKE"
    ));
}

#[test]
fn canonical_form_drift_covers_scheme_www_and_trailing_slash() {
    assert!(fires(
        &inputs(vec![canonical_to("/p", "http://example.com/p")]),
        "CRAWL_CANONICAL_FORM_DRIFT"
    ));
    assert!(fires(
        &inputs(vec![canonical_to("/p", "https://www.example.com/p")]),
        "CRAWL_CANONICAL_FORM_DRIFT"
    ));
    assert!(fires(
        &inputs(vec![canonical_to("/p/", "https://example.com/p")]),
        "CRAWL_CANONICAL_FORM_DRIFT"
    ));
    assert!(!fires(
        &inputs(vec![canonical_to("/p", "https://example.com/p")]),
        "CRAWL_CANONICAL_FORM_DRIFT"
    ));
}

#[test]
fn paginated_page_must_canonicalize_to_itself_unless_first() {
    let later = canonical_to("/blog?page=2", "https://example.com/blog");
    assert!(fires(&inputs(vec![later]), "CRAWL_PAGINATION_CANONICAL"));
    let first = canonical_to("/blog?page=1", "https://example.com/blog");
    assert!(!fires(&inputs(vec![first]), "CRAWL_PAGINATION_CANONICAL"));
    let own = canonical_to("/blog?page=2", "https://example.com/blog?page=2");
    assert!(!fires(&inputs(vec![own]), "CRAWL_PAGINATION_CANONICAL"));
}

#[test]
fn noindex_paginated_page_is_flagged() {
    let noindex = with_head(
        "/blog?page=2",
        "<meta name=\"robots\" content=\"noindex\">",
        "",
    );
    assert!(fires(&inputs(vec![noindex]), "CRAWL_PAGINATION_NOINDEX"));
    assert!(!fires(
        &inputs(vec![with_head("/blog?page=2", "", "")]),
        "CRAWL_PAGINATION_NOINDEX"
    ));
}

#[test]
fn robots_syntax_flags_stray_lines_and_unknown_names() {
    let bad = with_robots(clean(), "User-agent: *\nDisallow: /x\nfoo bar\nFoo: bar");
    assert!(fires(&bad, "TECH_ROBOTS_SYNTAX"));
    let early = with_robots(clean(), "Disallow: /x\nUser-agent: *");
    assert!(fires(&early, "TECH_ROBOTS_SYNTAX"));
    assert!(!fires(&clean(), "TECH_ROBOTS_SYNTAX"));
}

#[test]
fn crawl_delay_of_ten_seconds_for_all_bots_is_flagged() {
    let slow = with_robots(clean(), "User-agent: *\nCrawl-delay: 10");
    assert!(fires(&slow, "CRAWL_CRAWL_DELAY"));
    let fast = with_robots(clean(), "User-agent: *\nCrawl-delay: 5");
    assert!(!fires(&fast, "CRAWL_CRAWL_DELAY"));
    let google = with_robots(clean(), "User-agent: Googlebot\nCrawl-delay: 30");
    assert!(!fires(&google, "CRAWL_CRAWL_DELAY"));
}

fn asset(kind: AssetKind, url: &str) -> AssetProbe {
    AssetProbe {
        kind,
        probe: probe(url, 200, &[], ""),
    }
}

#[test]
fn blocked_scripts_and_images_are_reported_by_kind() {
    let mut script = clean();
    script.robots_txt = Some("User-agent: *\nDisallow: /private/".to_string());
    script.probes.assets = vec![asset(
        AssetKind::Script,
        "https://example.com/private/app.js",
    )];
    assert!(fires(&script, "CRAWL_BLOCKED_RESOURCES"));
    let mut image = clean();
    image.robots_txt = Some("User-agent: *\nDisallow: /private/".to_string());
    image.probes.assets = vec![asset(AssetKind::Image, "https://example.com/private/a.png")];
    assert!(fires(&image, "CRAWL_BLOCKED_IMAGES"));
    assert!(!fires(&image, "CRAWL_BLOCKED_RESOURCES"));
    let mut open = clean();
    open.probes.assets = vec![asset(AssetKind::Script, "https://example.com/app.js")];
    assert!(!fires(&open, "CRAWL_BLOCKED_RESOURCES"));
}

#[test]
fn sitemap_on_another_host_fails_the_domain_check() {
    let mut i = clean();
    i.sitemap = Some(vec![
        "https://example.com/".into(),
        "https://other.org/x".into(),
    ]);
    let found = findings(&i, "CRAWL_SITEMAP_DOMAIN");
    assert_eq!(found[0].severity, SignalSeverity::Fail);
    let mut www = clean();
    www.sitemap = Some(vec!["https://www.example.com/".into()]);
    assert!(!fires(&www, "CRAWL_SITEMAP_DOMAIN"));
    assert!(!fires(&clean(), "CRAWL_SITEMAP_DOMAIN"));
}

#[test]
fn repeated_sitemap_urls_are_duplicates() {
    let mut i = clean();
    i.sitemap = Some(vec![
        "https://example.com/".into(),
        "https://example.com/".into(),
    ]);
    assert!(fires(&i, "CRAWL_SITEMAP_DUPLICATES"));
    assert!(!fires(&clean(), "CRAWL_SITEMAP_DUPLICATES"));
}

#[test]
fn sitemap_url_disallowed_by_robots_is_flagged() {
    let mut i = with_robots(clean(), "User-agent: *\nDisallow: /private/");
    i.sitemap = Some(vec!["https://example.com/private/x".into()]);
    assert!(fires(&i, "CRAWL_SITEMAP_DISALLOWED"));
    assert!(!fires(&clean(), "CRAWL_SITEMAP_DISALLOWED"));
}

#[test]
fn noindex_page_in_sitemap_is_flagged() {
    let thanks = with_head("/thanks", "<meta name=\"robots\" content=\"noindex\">", "");
    let i = with_sitemap(
        inputs(vec![plain("/", "<html></html>"), thanks]),
        &["https://example.com/thanks"],
    );
    assert!(fires(&i, "CRAWL_NOINDEX_IN_SITEMAP"));
    let ok = with_sitemap(
        inputs(vec![
            plain("/", "<html></html>"),
            with_head("/thanks", "", ""),
        ]),
        &["https://example.com/thanks"],
    );
    assert!(!fires(&ok, "CRAWL_NOINDEX_IN_SITEMAP"));
}

#[test]
fn sitemap_listing_a_non_canonical_page_is_flagged() {
    let about = canonical_to("/about", "https://example.com/");
    let i = with_sitemap(
        inputs(vec![plain("/", "<html></html>"), about]),
        &["https://example.com/about"],
    );
    assert!(fires(&i, "CRAWL_SITEMAP_NON_CANONICAL"));
    assert!(!fires(&clean(), "CRAWL_SITEMAP_NON_CANONICAL"));
}

#[test]
fn indexable_page_missing_from_sitemap_is_advisory() {
    let i = with_sitemap(
        inputs(vec![
            plain("/", "<html></html>"),
            plain("/about", "<html></html>"),
        ]),
        &["https://example.com/"],
    );
    let found = findings(&i, "CRAWL_INDEXABLE_NOT_IN_SITEMAP");
    assert_eq!(found.len(), 1);
    assert!(!found[0].penalized);
    assert!(!fires(&clean(), "CRAWL_INDEXABLE_NOT_IN_SITEMAP"));
}

#[test]
fn listed_page_with_two_do_not_index_signals_conflicts() {
    let about = with_head("/about", "<meta name=\"robots\" content=\"noindex\">", "");
    let mut i = with_robots(
        inputs(vec![plain("/", "<html></html>"), about]),
        "User-agent: *\nDisallow: /about",
    );
    i.sitemap = Some(vec!["https://example.com/about".into()]);
    assert!(fires(&i, "CRAWL_CONFLICTING_INDEX_SIGNALS"));
    let mut single = with_sitemap(
        inputs(vec![
            plain("/", "<html></html>"),
            with_head("/about", "<meta name=\"robots\" content=\"noindex\">", ""),
        ]),
        &["https://example.com/about"],
    );
    single.robots_txt = None;
    assert!(!fires(&single, "CRAWL_CONFLICTING_INDEX_SIGNALS"));
}

#[test]
fn robots_block_on_a_noindex_page_conflicts() {
    let about = with_head("/about", "<meta name=\"robots\" content=\"noindex\">", "");
    let i = with_robots(
        inputs(vec![plain("/", "<html></html>"), about]),
        "User-agent: *\nDisallow: /about",
    );
    assert!(fires(&i, "CRAWL_ROBOTS_NOINDEX_CONFLICT"));
    assert!(!fires(&clean(), "CRAWL_ROBOTS_NOINDEX_CONFLICT"));
}

#[test]
fn robots_block_on_an_indexable_page_is_advisory() {
    let i = with_robots(clean(), "User-agent: *\nDisallow: /about");
    let found = findings(&i, "CRAWL_ROBOTS_BLOCKED_INDEXABLE");
    assert_eq!(found.len(), 1);
    assert!(!found[0].penalized);
    assert!(!fires(&clean(), "CRAWL_ROBOTS_BLOCKED_INDEXABLE"));
}

#[test]
fn noindexed_pages_are_rolled_up_as_advisory() {
    let about = with_head("/about", "<meta name=\"robots\" content=\"noindex\">", "");
    let i = inputs(vec![plain("/", "<html></html>"), about]);
    let found = findings(&i, "CRAWL_NOINDEX_PAGES_SITE");
    assert_eq!(found.len(), 1);
    assert!(!found[0].penalized);
    assert!(!fires(&clean(), "CRAWL_NOINDEX_PAGES_SITE"));
}

#[test]
fn indexable_search_result_pages_are_flagged() {
    let search = plain(
        "/search?q=shoes",
        "<html><head><title>Results</title></head><body><h1>shoes</h1></body></html>",
    );
    assert!(fires(
        &inputs(vec![search]),
        "CRAWL_SEARCH_RESULTS_INDEXABLE"
    ));
    let tracked = plain("/search?utm_source=x", "<html></html>");
    assert!(!fires(
        &inputs(vec![tracked]),
        "CRAWL_SEARCH_RESULTS_INDEXABLE"
    ));
    let hidden = with_head(
        "/search?q=shoes",
        "<meta name=\"robots\" content=\"noindex\">",
        "",
    );
    assert!(!fires(
        &inputs(vec![hidden]),
        "CRAWL_SEARCH_RESULTS_INDEXABLE"
    ));
}

#[test]
fn single_page_with_sections_and_no_other_links_is_reported() {
    let body = "<a href=\"#about\">a</a><a href=\"#services\">s</a><a href=\"#contact\">c</a>\
        <section id=\"about\">x</section><section id=\"services\">y</section><section id=\"contact\">z</section>";
    let one = inputs(vec![with_head("/", "", body)]);
    let found = findings(&one, "CRAWL_SINGLE_PAGE_SITE");
    assert_eq!(found.len(), 1);
    assert!(!found[0].penalized);
    let linked = format!("{body}<a href=\"/about\">more</a>");
    assert!(!fires(
        &inputs(vec![with_head("/", "", &linked)]),
        "CRAWL_SINGLE_PAGE_SITE"
    ));
}

#[test]
fn www_variant_serving_content_is_flagged() {
    let mut i = clean();
    i.probes.www_variant = Some(probe("https://www.example.com/", 200, &[], ""));
    assert!(fires(&i, "TECH_WWW_REDIRECT"));
    let mut redirect = clean();
    redirect.probes.www_variant = Some(probe("https://www.example.com/", 301, &[], ""));
    assert!(!fires(&redirect, "TECH_WWW_REDIRECT"));
}

#[test]
fn trailing_slash_variant_serving_content_is_flagged_for_non_root() {
    let mut about = inputs(vec![plain("/about", "<html><body>x</body></html>")]);
    about.start_url = format!("{BASE}/about");
    about.probes = Probes {
        trailing_slash: Some(probe("https://example.com/about/", 200, &[], "")),
        ..Default::default()
    };
    assert!(fires(&about, "TECH_TRAILING_SLASH"));
    let mut root = clean();
    root.probes.trailing_slash = Some(probe("https://example.com", 200, &[], ""));
    assert!(!fires(&root, "TECH_TRAILING_SLASH"));
}

#[test]
fn temporary_root_redirect_is_flagged() {
    let mut temp = clean();
    temp.probes.http_root = Some(probe(
        "http://example.com/",
        302,
        &[("location", "https://example.com/")],
        "",
    ));
    assert!(fires(&temp, "REDIRECT_TYPE"));
    let mut permanent = clean();
    permanent.probes.http_root = Some(probe(
        "http://example.com/",
        301,
        &[("location", "https://example.com/")],
        "",
    ));
    assert!(!fires(&permanent, "REDIRECT_TYPE"));
}

#[test]
fn stock_or_linkless_404_page_is_flagged_and_soft_404_fails() {
    let mut stock = clean();
    stock.probes.not_found = Some(probe(
        "https://example.com/x",
        404,
        &[],
        "<center>nginx</center>",
    ));
    assert!(fires(&stock, "CRAWL_CUSTOM_404"));
    let mut custom = clean();
    custom.probes.not_found = Some(probe(
        "https://example.com/x",
        404,
        &[],
        "<h1>Gone</h1><a href=\"/\">Home</a>",
    ));
    assert!(!fires(&custom, "CRAWL_CUSTOM_404"));
    let mut soft = clean();
    soft.probes.not_found = Some(probe("https://example.com/x", 200, &[], ""));
    assert_eq!(
        findings(&soft, "TECH_SOFT_404")[0].severity,
        SignalSeverity::Fail
    );
}

#[test]
fn canonical_target_blocked_by_robots_is_flagged() {
    let i = with_robots(
        inputs(vec![
            plain("/", "<html></html>"),
            canonical_to("/about", "/private/x"),
        ]),
        "User-agent: *\nDisallow: /private/",
    );
    assert!(fires(&i, "CRAWL_CANONICAL_TO_DISALLOWED"));
    assert!(!fires(&clean(), "CRAWL_CANONICAL_TO_DISALLOWED"));
}

#[test]
fn canonical_pointing_at_a_page_that_canonicalizes_again_is_a_chain() {
    let chain = inputs(vec![
        canonical_to("/a", "/b"),
        canonical_to("/b", "/c"),
        canonical_to("/c", "/c"),
    ]);
    assert!(fires(&chain, "CRAWL_CANONICAL_CHAIN"));
    let direct = inputs(vec![canonical_to("/a", "/b"), canonical_to("/b", "/b")]);
    assert!(!fires(&direct, "CRAWL_CANONICAL_CHAIN"));
}

#[test]
fn canonical_links_that_return_to_the_page_form_a_loop() {
    let looped = inputs(vec![
        canonical_to("/a", "/b"),
        canonical_to("/b", "/a"),
        canonical_to("/c", "/c"),
    ]);
    let found = findings(&looped, "CRAWL_CANONICAL_LOOP");
    assert_eq!(found.len(), 2);
    let selfref = inputs(vec![canonical_to("/c", "/c")]);
    assert!(!fires(&selfref, "CRAWL_CANONICAL_LOOP"));
}

#[test]
fn canonical_through_a_redirect_is_flagged() {
    let mut i = inputs(vec![canonical_to("/a", "/b"), canonical_to("/b", "/b")]);
    i.link_targets = vec![LinkTarget {
        url: format!("{BASE}/b"),
        status: 200,
        hops: 1,
        final_url: format!("{BASE}/b"),
        sources: vec![],
    }];
    assert!(fires(&i, "CRAWL_CANONICAL_REDIRECT"));
    i.link_targets[0].hops = 0;
    assert!(!fires(&i, "CRAWL_CANONICAL_REDIRECT"));
}

fn alt_page(path: &str, alts: &[(&str, &str)]) -> CrawledPage {
    let links: String = alts
        .iter()
        .map(|(lang, href)| format!("<link rel=\"alternate\" hreflang=\"{lang}\" href=\"{href}\">"))
        .collect();
    with_head(path, &links, "")
}

#[test]
fn hreflang_pointing_at_noindex_is_flagged() {
    let home = alt_page("/", &[("fr", "/fr")]);
    let fr_noindex = with_head("/fr", "<meta name=\"robots\" content=\"noindex\">", "");
    assert!(fires(
        &inputs(vec![home.clone(), fr_noindex]),
        "CRAWL_HREFLANG_TO_NOINDEX"
    ));
    let fr_ok = alt_page("/fr", &[("en", "/")]);
    assert!(!fires(
        &inputs(vec![home, fr_ok]),
        "CRAWL_HREFLANG_TO_NOINDEX"
    ));
}

#[test]
fn hreflang_pointing_at_robots_blocked_page_is_flagged() {
    let i = with_robots(
        inputs(vec![
            alt_page("/", &[("fr", "/fr")]),
            alt_page("/fr", &[("en", "/")]),
        ]),
        "User-agent: *\nDisallow: /fr",
    );
    assert!(fires(&i, "CRAWL_HREFLANG_TO_DISALLOWED"));
}

#[test]
fn hreflang_on_a_robots_blocked_page_is_flagged() {
    let i = with_robots(
        inputs(vec![
            plain("/", "<html></html>"),
            alt_page("/about", &[("fr", "/fr")]),
        ]),
        "User-agent: *\nDisallow: /about",
    );
    assert!(fires(&i, "CRAWL_HREFLANG_DISALLOWED_TARGET"));
    assert!(!fires(&clean(), "CRAWL_HREFLANG_DISALLOWED_TARGET"));
}

#[test]
fn two_pages_giving_one_url_different_languages_conflict() {
    let i = inputs(vec![
        alt_page("/", &[("fr", "/x")]),
        alt_page("/about", &[("de", "/x")]),
        plain("/x", "<html></html>"),
    ]);
    assert!(fires(&i, "CRAWL_HREFLANG_INCOMING_CONFLICT"));
    let agree = inputs(vec![
        alt_page("/", &[("fr", "/x")]),
        alt_page("/about", &[("fr", "/x")]),
        plain("/x", "<html></html>"),
    ]);
    assert!(!fires(&agree, "CRAWL_HREFLANG_INCOMING_CONFLICT"));
}

#[test]
fn hreflang_target_must_annotate_back() {
    let one_way = inputs(vec![
        alt_page("/", &[("fr", "/fr")]),
        plain("/fr", "<html></html>"),
    ]);
    assert!(fires(&one_way, "CRAWL_HREFLANG_RECIPROCITY"));
    let both = inputs(vec![
        alt_page("/", &[("fr", "/fr")]),
        alt_page("/fr", &[("en", "/")]),
    ]);
    assert!(!fires(&both, "CRAWL_HREFLANG_RECIPROCITY"));
}

#[test]
fn paginated_link_that_breaks_is_flagged() {
    let mut i = clean();
    i.link_targets = vec![LinkTarget {
        url: format!("{BASE}/blog?page=3"),
        status: 404,
        hops: 0,
        final_url: format!("{BASE}/blog?page=3"),
        sources: vec![],
    }];
    assert!(fires(&i, "CRAWL_PAGINATION_BROKEN"));
    i.link_targets[0].status = 200;
    assert!(!fires(&i, "CRAWL_PAGINATION_BROKEN"));
}

#[test]
fn rel_next_chain_that_returns_is_a_loop() {
    let looped = inputs(vec![
        with_head("/p1", "<link rel=\"next\" href=\"/p2\">", ""),
        with_head("/p2", "<link rel=\"next\" href=\"/p1\">", ""),
    ]);
    assert!(fires(&looped, "CRAWL_PAGINATION_LOOP"));
    let chain = inputs(vec![
        with_head("/p1", "<link rel=\"next\" href=\"/p2\">", ""),
        with_head("/p2", "<link rel=\"next\" href=\"/p3\">", ""),
        with_head("/p3", "", ""),
    ]);
    assert!(!fires(&chain, "CRAWL_PAGINATION_LOOP"));
}

#[test]
fn numbered_pagination_with_a_gap_is_flagged() {
    let gap = inputs(vec![
        plain("/blog?page=1", "<html></html>"),
        plain("/blog?page=2", "<html></html>"),
        plain("/blog?page=4", "<html></html>"),
    ]);
    assert!(fires(&gap, "CRAWL_PAGINATION_SEQUENCE"));
    let full = inputs(vec![
        plain("/blog?page=1", "<html></html>"),
        plain("/blog?page=2", "<html></html>"),
        plain("/blog?page=3", "<html></html>"),
    ]);
    assert!(!fires(&full, "CRAWL_PAGINATION_SEQUENCE"));
}

#[test]
fn pagination_parses_path_and_query_forms() {
    let seg = pagination("https://x.com/blog/page/3").expect("paginated");
    assert_eq!(seg.number, Some(3));
    assert_eq!(
        seg.base,
        normalize("https://x.com/blog").unwrap_or_default()
    );
    assert!(!seg.first);
    let kept = pagination("https://x.com/a?page=2&sort=asc").expect("paginated");
    assert_eq!(
        kept.base,
        normalize("https://x.com/a?sort=asc").unwrap_or_default()
    );
    assert!(pagination("https://x.com/p?id=5").is_none());
    assert!(pagination("https://x.com/a?p=5").is_none());
    assert!(
        pagination("https://x.com/a?offset=0")
            .expect("paginated")
            .first
    );
}

#[test]
fn path_and_query_always_starts_with_a_slash() {
    assert_eq!(path_and_query("https://e.com"), "/");
    assert_eq!(path_and_query("https://e.com/a?b=1#frag"), "/a?b=1");
    assert_eq!(path_and_query("https://e.com?x=1"), "/?x=1");
}

#[test]
fn sample_lists_five_and_counts_the_rest() {
    let items: Vec<String> = (1..=7).map(|n| n.to_string()).collect();
    assert_eq!(sample(&items), "1, 2, 3, 4, 5 (+2 more)");
    assert_eq!(sample(&items[..2]), "1, 2");
}

#[test]
fn robots_googlebot_falls_back_to_the_wildcard_group() {
    let robots = Robots::parse_for("User-agent: *\nDisallow: /x", "Googlebot");
    assert!(!robots.allows("/x/y"));
}
