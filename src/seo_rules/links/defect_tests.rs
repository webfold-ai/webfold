//! Defect reproductions for the links family: the planted snippet on a page that is not the start
//! page, with only the link scan's asset facts, plus the control that must stay silent.

use super::facts::crawl_capped;
use super::page_checks;
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};
use crate::seo_probe::linkscan::{AnchorFact, AssetFact};

const BASE: &str = "https://site.example";

fn page(path: &str, html: &str) -> CrawledPage {
    CrawledPage {
        url: format!("{BASE}{path}"),
        status: 200,
        html: html.to_string(),
        ..Default::default()
    }
}

fn image_asset(page_path: &str, path: &str, status: u16) -> AssetFact {
    AssetFact {
        page: format!("{BASE}{page_path}"),
        kind: "image",
        url: format!("{BASE}{path}"),
        status,
        final_url: format!("{BASE}{path}"),
        ..Default::default()
    }
}

const PAGE: &str = "<html><head><title>Image page for the site</title></head><body><h1>Hero</h1><img src=\"/images/missing-hero.png\" alt=\"Hero\" width=\"800\" height=\"400\"></body></html>";
const CONTROL: &str = "<html><head><title>Image page for the site</title></head><body><h1>Hero</h1><img src=\"/images/hero.png\" alt=\"Hero\" width=\"800\" height=\"400\"></body></html>";

fn anchor(page: &str, href: &str, target: &str, is_internal: bool) -> AnchorFact {
    AnchorFact {
        page: format!("{BASE}{page}"),
        href: href.to_string(),
        text: String::new(),
        rel: Vec::new(),
        target: Some(format!("{BASE}{target}")),
        is_internal,
        in_nav: false,
        in_footer: false,
        in_main: true,
        has_onclick: false,
        aria_label: None,
        title: None,
        wraps_image_alt: None,
    }
}

fn run(i: &SiteInputs, is_start: bool) -> Vec<Finding> {
    page_checks(i, &i.pages[1], is_start)
}

fn inputs_with(assets: Vec<AssetFact>) -> SiteInputs {
    let mut i = SiteInputs {
        start_url: format!("{BASE}/"),
        pages: vec![
            page("/", "<html><head><title>Home</title></head><body><h1>Home</h1></body></html>"),
            page("/d/image-broken.html", PAGE),
        ],
        ..Default::default()
    };
    i.probes.linkscan.assets = assets;
    i
}

#[test]
fn image_source_that_the_link_scan_saw_404_is_broken_on_an_inner_page() {
    let i = inputs_with(vec![image_asset("/d/image-broken.html", "/images/missing-hero.png", 404)]);
    let found = run(&i, false);
    assert!(found.iter().any(|f| f.code == "IMG_BROKEN"), "{found:?}");
}

#[test]
fn image_that_answered_2xx_or_was_never_probed_is_not_broken() {
    let ok = inputs_with(vec![image_asset("/d/image-broken.html", "/images/missing-hero.png", 200)]);
    assert!(!run(&ok, false).iter().any(|f| f.code == "IMG_BROKEN"));
    // No probe at all (budget spent): unknown, not broken.
    let unknown = inputs_with(vec![]);
    assert!(!run(&unknown, false).iter().any(|f| f.code == "IMG_BROKEN"));
    let mut control = inputs_with(vec![image_asset("/d/image-broken.html", "/images/hero.png", 200)]);
    control.pages[1].html = CONTROL.to_string();
    assert!(!run(&control, false).iter().any(|f| f.code == "IMG_BROKEN"));
}

#[test]
fn an_index_alias_of_the_start_page_does_not_cap_the_crawl() {
    // The start page links to /index.html, which is the start page itself: no page was missed.
    let mut i = inputs_with(vec![]);
    i.probes.linkscan.crawl_capped = true;
    i.probes.linkscan.anchors = vec![anchor("/", "/index.html", "/index.html", true)];
    assert!(!crawl_capped(&i));
}

#[test]
fn a_linked_page_that_was_never_fetched_caps_the_crawl() {
    let mut i = inputs_with(vec![]);
    i.probes.linkscan.crawl_capped = true;
    i.probes.linkscan.anchors = vec![anchor("/", "/missing.html", "/missing.html", true)];
    assert!(crawl_capped(&i));
}
