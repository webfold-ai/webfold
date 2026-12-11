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
            page(
                "/",
                "<html><head><title>Home</title></head><body><h1>Home</h1></body></html>",
            ),
            page("/d/image-broken.html", PAGE),
        ],
        ..Default::default()
    };
    i.probes.linkscan.assets = assets;
    i
}

#[test]
fn image_source_that_the_link_scan_saw_404_is_broken_on_an_inner_page() {
    let i = inputs_with(vec![image_asset(
        "/d/image-broken.html",
        "/images/missing-hero.png",
        404,
    )]);
    let found = run(&i, false);
    assert!(found.iter().any(|f| f.code == "IMG_BROKEN"), "{found:?}");
}

#[test]
fn image_that_answered_2xx_or_was_never_probed_is_not_broken() {
    let ok = inputs_with(vec![image_asset(
        "/d/image-broken.html",
        "/images/missing-hero.png",
        200,
    )]);
    assert!(!run(&ok, false).iter().any(|f| f.code == "IMG_BROKEN"));
    // No probe at all (budget spent): unknown, not broken.
    let unknown = inputs_with(vec![]);
    assert!(!run(&unknown, false).iter().any(|f| f.code == "IMG_BROKEN"));
    let mut control = inputs_with(vec![image_asset(
        "/d/image-broken.html",
        "/images/hero.png",
        200,
    )]);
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

use crate::seo_probe::layoutfacts::{ElementFact, LayoutFacts, Rect, ViewportFacts};

fn one_page(html: &str) -> SiteInputs {
    SiteInputs {
        start_url: format!("{BASE}/"),
        pages: vec![page("/", html)],
        ..Default::default()
    }
}

fn mobile_layout(content: i64, elements: Vec<ElementFact>, tap: Vec<String>) -> LayoutFacts {
    LayoutFacts {
        mobile: ViewportFacts {
            width: 390,
            content_width: content,
            ..Default::default()
        },
        elements,
        tap_targets_small_mobile: tap,
        ..Default::default()
    }
}

fn element(tag: &str, selector: &str, x: i64, w: i64) -> ElementFact {
    ElementFact {
        tag: tag.to_string(),
        selector: selector.to_string(),
        mobile: Some(Rect { x, y: 0, w, h: 29 }),
        ..Default::default()
    }
}

fn with_layout(html: &str, layout: LayoutFacts) -> SiteInputs {
    let mut i = one_page(html);
    i.probes.layout = vec![layout];
    i
}

const SCROLL_PAGE: &str = "<html><head><title>Scroll page for the site</title></head><body><main><img src=\"/hero.png\" width=\"800\" height=\"450\" alt=\"Hero\"></main></body></html>";

#[test]
fn overflow_caused_only_by_an_image_is_not_reported_as_scrolling() {
    let img = with_layout(
        SCROLL_PAGE,
        mobile_layout(824, vec![element("img", "main > img", 24, 800)], vec![]),
    );
    assert!(!run_page(&img)
        .iter()
        .any(|f| f.code == "MOBILE_HORIZONTAL_SCROLL"));
    let div = with_layout(
        SCROLL_PAGE,
        mobile_layout(824, vec![element("div", "main > div", 0, 824)], vec![]),
    );
    assert!(run_page(&div)
        .iter()
        .any(|f| f.code == "MOBILE_HORIZONTAL_SCROLL"));
}

#[test]
fn tap_target_parked_off_screen_is_not_a_tap_target() {
    let i = with_layout(
        SCROLL_PAGE,
        mobile_layout(
            390,
            vec![element("a", "html > body > a", -1000, 151)],
            vec![
                "html > body > a (151x29)".to_string(),
                "main > a (44x29)".to_string(),
            ],
        ),
    );
    let tap = run_page(&i)
        .into_iter()
        .find(|f| f.code == "MOBILE_TAP_TARGET_SMALL")
        .expect("the on-screen link is still a tap target");
    assert!(tap.message.contains("1 link"), "{}", tap.message);
    assert!(!tap.message.contains("html > body > a"), "{}", tap.message);
}

#[test]
fn css_that_caps_images_makes_the_fixed_width_claim_untrue() {
    let plain = one_page(CONTROL);
    assert!(run_page(&plain)
        .iter()
        .any(|f| f.code == "IMG_NOT_RESPONSIVE"));
    let styled = one_page(&CONTROL.replace(
        "<body>",
        "<style>img{max-width:100%;height:auto}</style><body>",
    ));
    assert!(!run_page(&styled)
        .iter()
        .any(|f| f.code == "IMG_NOT_RESPONSIVE"));
}

fn run_page(i: &SiteInputs) -> Vec<Finding> {
    page_checks(i, &i.pages[0], true)
}

#[test]
fn observations_are_informational_and_never_penalised() {
    let html = "<html><head><title>Observed page for the site</title><link rel=\"alternate\" hreflang=\"en\" href=\"/\"></head><body><h1>x</h1><a href=\"https://other.example/x\">out</a></body></html>";
    let mut i = one_page(html);
    let url = format!("{BASE}/");
    i.pages[0].analysis = crate::seo::analyze(
        &url,
        &url,
        "# Observed page\n\n[out](https://other.example/x)",
        html,
    );
    let found = run_page(&i);
    for code in ["EXTERNAL_LINK_OBSERVED", "HREFLANG_ALTERNATES_OBSERVED"] {
        let f = found.iter().find(|f| f.code == code);
        assert!(
            f.is_some_and(|f| !f.penalized),
            "{code} missing or penalised"
        );
    }
    assert!(!found
        .iter()
        .any(|f| f.code == "I18N_HREFLANG_MISSING" && f.message.contains("alternate")));
}
