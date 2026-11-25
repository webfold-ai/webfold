//! Offline tests for the layout facts collector. They run `collect` against an in-memory backend.

use super::{collect, LayoutFacts};
use crate::fetch::{FetchBackend, FetchOptions, FetchResponse};
use crate::seo::SeoAnalysis;
use crate::seo_audit::CrawledPage;
use crate::seo_probe::render::RenderFacts;
use crate::seo_probe::{AuditOptions, ProbeCx};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;

pub(super) const ORIGIN: &str = "https://ex.test";

/// Serves a fixed set of URLs. Anything else is a 404. Counts every request it answers.
pub(super) struct MockSite {
    routes: HashMap<String, (u16, String)>,
    hits: std::sync::Mutex<Vec<String>>,
}

impl MockSite {
    pub(super) fn new(routes: &[(&str, u16, &str)]) -> Self {
        MockSite {
            routes: routes
                .iter()
                .map(|(u, s, b)| (u.to_string(), (*s, b.to_string())))
                .collect(),
            hits: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn hits_for(&self, url: &str) -> usize {
        self.hits
            .lock()
            .map(|h| h.iter().filter(|u| *u == url).count())
            .unwrap_or(0)
    }
}

impl FetchBackend for MockSite {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        _options: &'a FetchOptions,
    ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            if let Ok(mut h) = self.hits.lock() {
                h.push(url.to_string());
            }
            let (status, body) = self
                .routes
                .get(url)
                .map(|(s, b)| (*s, b.clone()))
                .unwrap_or((404, String::new()));
            Ok(FetchResponse {
                status,
                headers: Vec::new(),
                body: body.into_bytes(),
            })
        })
    }
}

pub(super) fn page(url: &str, status: u16, html: &str) -> CrawledPage {
    CrawledPage {
        final_url: None,
        url: url.to_string(),
        status,
        analysis: SeoAnalysis::default(),
        html: html.to_string(),
        headers: Vec::new(),
        fetch_ms: 0,
        ..Default::default()
    }
}

pub(super) fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
}

/// Collect facts for one page served at `ORIGIN/` with the given linked sheets.
pub(super) fn facts_for(html: &str, sheets: &[(&str, &str)]) -> LayoutFacts {
    let mut routes: Vec<(&str, u16, &str)> = vec![("https://ex.test/page", 200, html)];
    routes.extend(sheets.iter().map(|(u, b)| (*u, 200, *b)));
    let site = MockSite::new(&routes);
    let rt = runtime();
    let options = AuditOptions::offline();
    let cx = ProbeCx {
        max_pages: 50,
        rt: rt.handle(),
        backend: &site,
        start: "https://ex.test/page",
        origin: ORIGIN,
        options: &options,
    };
    let pages = vec![page("https://ex.test/page", 200, html)];
    let mut out = collect(&cx, &pages, &[]);
    assert_eq!(out.len(), 1);
    out.remove(0)
}

pub(super) fn by_id<'a>(f: &'a LayoutFacts, id: &str) -> &'a super::ElementFact {
    f.elements
        .iter()
        .find(|e| e.id.as_deref() == Some(id))
        .unwrap_or_else(|| panic!("no element with id {id}"))
}

#[test]
fn low_contrast_text_is_an_a11y_fact_with_low_contrast() {
    let f = facts_for(
        r##"<html lang="en"><head><title>Low contrast page title here</title></head>
        <body><p id="weak" style="color:#777777;background:#ffffff">Pale words on white</p></body></html>"##,
        &[],
    );
    assert!(f.error.is_none(), "{:?}", f.error);
    assert!(
        f.a11y
            .iter()
            .any(|a| a.rule == "contrast-minimum" && a.sc == "1.4.3"),
        "{:?}",
        f.a11y
    );
    let p = by_id(&f, "weak");
    let contrast = p.contrast.expect("contrast of text element");
    assert!(contrast < 4.5, "contrast {contrast}");
    assert_eq!(p.color.as_deref(), Some("#777777"));
    assert!(f.a11y_rules_run.iter().any(|r| r == "contrast-minimum"));
}

#[test]
fn twenty_pixel_link_is_a_small_mobile_tap_target() {
    let f = facts_for(
        r#"<html><head><title>Tap target page</title></head><body>
        <a href="/x" id="tiny" style="display:block;width:20px;height:20px">x</a>
        </body></html>"#,
        &[],
    );
    assert!(
        f.tap_targets_small_mobile
            .iter()
            .any(|s| s.contains("(20x20)")),
        "{:?}",
        f.tap_targets_small_mobile
    );
}

#[test]
fn adjacent_small_links_form_a_close_pair() {
    let f = facts_for(
        r#"<html><head><title>Crowded links</title></head><body>
        <a href="/a" style="display:block;width:20px;height:20px">A</a>
        <a href="/b" style="display:block;width:20px;height:20px">B</a>
        </body></html>"#,
        &[],
    );
    assert!(
        !f.tap_targets_close_mobile.is_empty(),
        "{:?}",
        f.tap_targets_close_mobile
    );
}

#[test]
fn page_wider_than_mobile_viewport_reports_horizontal_scroll() {
    let f = facts_for(
        r#"<html><head><title>Wide page</title></head><body>
        <div id="wide" style="width:900px;height:20px">wide</div></body></html>"#,
        &[],
    );
    assert_eq!(f.mobile.width, 390);
    assert!(f.mobile.content_width > 390, "{:?}", f.mobile);
    assert_eq!(f.desktop.width, 1280);
}

#[test]
fn mobile_media_query_changes_the_mobile_layout() {
    let f = facts_for(
        r#"<html><head><title>Responsive width</title>
        <style>#a{width:900px}@media (max-width:600px){#a{width:100px}}</style></head>
        <body><div id="a">box</div></body></html>"#,
        &[],
    );
    let a = by_id(&f, "a");
    assert_eq!(a.desktop.map(|r| r.w), Some(900));
    assert_eq!(a.mobile.map(|r| r.w), Some(100));
    assert!(f.mobile.content_width <= 390, "{:?}", f.mobile);
}

#[test]
fn linked_stylesheet_is_fetched_parsed_and_its_hidden_text_recorded() {
    let f = facts_for(
        r#"<html><head><title>Linked sheet page</title>
        <link rel="stylesheet" href="/site.css"></head>
        <body><p class="gone">Secret words here</p></body></html>"#,
        &[("https://ex.test/site.css", ".gone{display:none}")],
    );
    assert_eq!(f.stylesheets.len(), 1);
    assert_eq!(f.stylesheets[0].status, 200);
    assert!(f.stylesheets[0].bytes > 0);
    assert!(
        f.hidden_text
            .iter()
            .any(|h| h.reason == "display:none" && h.chars == "Secretwordshere".chars().count()),
        "{:?}",
        f.hidden_text
    );
}

#[test]
fn imported_sheet_is_followed_one_level() {
    let f = facts_for(
        r#"<html><head><title>Import page</title>
        <link rel="stylesheet" href="/main.css"></head>
        <body><p class="base-hide">Imported hide</p></body></html>"#,
        &[
            (
                "https://ex.test/main.css",
                r#"@import url("/base.css"); p{color:#000}"#,
            ),
            ("https://ex.test/base.css", ".base-hide{display:none}"),
        ],
    );
    assert_eq!(
        f.stylesheets[0].imports,
        vec!["https://ex.test/base.css".to_string()]
    );
    assert_eq!(f.css.import_chain_depth, 1);
    assert!(
        f.hidden_text.iter().any(|h| h.reason == "display:none"),
        "{:?}",
        f.hidden_text
    );
}

#[test]
fn shared_sheet_is_fetched_once_across_pages() {
    let html = r#"<html><head><title>Shared sheet</title>
        <link rel="stylesheet" href="/shared.css"></head><body><p>x</p></body></html>"#;
    let site = MockSite::new(&[
        ("https://ex.test/one", 200, html),
        ("https://ex.test/two", 200, html),
        ("https://ex.test/shared.css", 200, "p{color:#000}"),
    ]);
    let rt = runtime();
    let options = AuditOptions::offline();
    let cx = ProbeCx {
        max_pages: 50,
        rt: rt.handle(),
        backend: &site,
        start: "https://ex.test/one",
        origin: ORIGIN,
        options: &options,
    };
    let pages = vec![
        page("https://ex.test/one", 200, html),
        page("https://ex.test/two", 200, html),
    ];
    let out = collect(&cx, &pages, &[]);
    assert_eq!(out.len(), 2);
    assert!(out.iter().all(|f| f.error.is_none()));
    assert_eq!(site.hits_for("https://ex.test/shared.css"), 1);
}

#[test]
fn focus_outline_removal_without_replacement_is_recorded() {
    let f = facts_for(
        r#"<html><head><title>Focus page</title><style>a:focus{outline:none}</style></head>
        <body><a href="/x">x</a></body></html>"#,
        &[],
    );
    assert_eq!(f.css.focus_outline_removed, vec!["a:focus".to_string()]);
}

#[test]
fn focus_outline_removal_with_replacement_is_not_recorded() {
    let f = facts_for(
        r#"<html><head><title>Focus page</title><style>a:focus{outline:none}
        a:focus-visible{box-shadow:0 0 0 3px #00f}</style></head>
        <body><a href="/x">x</a></body></html>"#,
        &[],
    );
    assert!(
        f.css.focus_outline_removed.is_empty(),
        "{:?}",
        f.css.focus_outline_removed
    );
}

#[test]
fn unused_rule_bytes_count_the_rule_that_matches_nothing() {
    let f = facts_for(
        r#"<html><head><title>Unused rule</title><style>.never-used{color:red}</style></head>
        <body><p>hi</p></body></html>"#,
        &[],
    );
    assert_eq!(f.css.unused_rule_bytes, ".never-used{color:red}".len());
    assert_eq!(f.css.total_rule_bytes, ".never-used{color:red}".len());
    assert!(!f.css.unused_check_truncated);
}

#[test]
fn hover_rules_are_judged_on_their_static_part() {
    let f = facts_for(
        r#"<html><head><title>Hover rule</title><style>a:hover{color:red}</style></head>
        <body><a href="/x">x</a></body></html>"#,
        &[],
    );
    assert_eq!(f.css.unused_rule_bytes, 0);
}

#[test]
fn fixed_full_screen_overlay_covers_the_mobile_viewport() {
    let f = facts_for(
        r#"<html><head><title>Interstitial page</title></head><body>
        <div id="ov" style="position:fixed;top:0;left:0;width:390px;height:844px">Subscribe now</div>
        </body></html>"#,
        &[],
    );
    let overlay = f
        .fixed_overlays
        .iter()
        .find(|o| o.selector.contains("div"))
        .unwrap_or_else(|| panic!("no overlay: {:?}", f.fixed_overlays));
    assert!(overlay.viewport_coverage > 0.99, "{overlay:?}");
}

#[test]
fn image_without_dimensions_above_the_fold_is_reported() {
    let f = facts_for(
        r#"<html><head><title>Hero image page</title></head><body>
        <img src="/hero.png" alt="hero" loading="lazy">
        </body></html>"#,
        &[],
    );
    assert_eq!(f.above_fold_images.len(), 1, "{:?}", f.above_fold_images);
    let img = &f.above_fold_images[0];
    assert!(!img.has_width_height_attrs);
    assert_eq!(img.loading_attr.as_deref(), Some("lazy"));
    assert_eq!(img.src.as_deref(), Some("https://ex.test/hero.png"));
}

#[test]
fn image_with_dimensions_has_the_attributes_flag() {
    let f = facts_for(
        r#"<html><head><title>Sized image</title></head><body>
        <img src="/a.png" width="300" height="200" fetchpriority="high">
        </body></html>"#,
        &[],
    );
    let img = f.images.first().expect("one image");
    assert!(img.has_width_height_attrs);
    assert_eq!(img.fetchpriority_attr.as_deref(), Some("high"));
    assert_eq!(img.desktop.map(|r| (r.w, r.h)), Some((300, 200)));
}

#[test]
fn title_pixel_width_grows_with_title_length() {
    let short = facts_for(
        "<html><head><title>Short</title></head><body></body></html>",
        &[],
    );
    let long = facts_for(
        "<html><head><title>A considerably longer title for measuring width</title></head><body></body></html>",
        &[],
    );
    let a = short.title_px.expect("short title width");
    let b = long.title_px.expect("long title width");
    assert!(b > a, "{a} vs {b}");
}

#[test]
fn description_and_viewport_meta_are_read() {
    let f = facts_for(
        r#"<html><head><title>Meta page</title>
        <meta name="description" content="A short description">
        <meta name="viewport" content="width=device-width, initial-scale=1, maximum-scale=1, user-scalable=no">
        </head><body></body></html>"#,
        &[],
    );
    assert!(f.description_px.is_some_and(|px| px > 0.0));
    assert!(f
        .viewport_meta
        .as_deref()
        .is_some_and(|c| c.contains("user-scalable=no")));
    assert!(f.user_scalable_no);
    assert_eq!(f.maximum_scale, Some(1.0));
}

#[test]
fn css_facts_read_font_face_media_and_colours() {
    let f = facts_for(
        r#"<html><head><title>Css facts</title><style>
        @font-face{font-family:"Inter X";src:url(/f.woff2) format("woff2");font-display:swap}
        @media (prefers-reduced-motion: reduce){p{animation:none}}
        p{color:#f00;font-family:"Inter X", sans-serif;transition:color 1s}
        </style></head><body><p>x</p></body></html>"#,
        &[],
    );
    assert_eq!(f.css.font_face.len(), 1);
    assert_eq!(f.css.font_face[0].family, "Inter X");
    assert_eq!(f.css.font_face[0].src.as_deref(), Some("/f.woff2"));
    assert_eq!(f.css.font_face[0].font_display.as_deref(), Some("swap"));
    assert!(f.css.has_reduced_motion_query);
    assert!(f.css.has_animation_or_transition);
    assert!(f
        .css
        .media_queries
        .iter()
        .any(|m| m.contains("prefers-reduced-motion")));
    assert!(
        f.css.colors.iter().any(|c| c == "#ff0000"),
        "{:?}",
        f.css.colors
    );
    assert!(f.css.font_families.iter().any(|n| n == "Inter X"));
}

#[test]
fn text_hidden_by_opacity_visibility_and_colour_is_recorded() {
    let f = facts_for(
        r##"<html><head><title>Hidden kinds</title></head><body>
        <p id="o" style="opacity:0">opacity text</p>
        <p id="v" style="visibility:hidden">visibility text</p>
        <p id="c" style="color:#fff;background:#fff">same colour text</p>
        <p id="i" style="text-indent:-9999px">indent text</p>
        </body></html>"##,
        &[],
    );
    let reasons: Vec<&str> = f.hidden_text.iter().map(|h| h.reason.as_str()).collect();
    for want in [
        "opacity:0",
        "visibility:hidden",
        "foreground equals background",
        "text-indent off-screen",
    ] {
        assert!(
            reasons.contains(&want),
            "missing {want}: {:?}",
            f.hidden_text
        );
    }
}

#[test]
fn largest_above_fold_is_reported_at_each_viewport() {
    let f = facts_for(
        r#"<html><head><title>Lcp page</title></head><body>
        <h1 style="font-size:48px">A big heading that is the largest block</h1>
        <p>small body</p></body></html>"#,
        &[],
    );
    let d = f.largest_above_fold_desktop.expect("desktop candidate");
    assert_eq!(d.kind, "text");
    assert!(d.area > 0);
    assert!(f.largest_above_fold_mobile.is_some());
}

#[test]
fn skipped_pages_get_an_error_and_keep_their_slot() {
    let html = "<html><head><title>Gone</title></head><body></body></html>";
    let site = MockSite::new(&[]);
    let rt = runtime();
    let options = AuditOptions::offline();
    let cx = ProbeCx {
        max_pages: 50,
        rt: rt.handle(),
        backend: &site,
        start: "https://ex.test/",
        origin: ORIGIN,
        options: &options,
    };
    let pages = vec![page("https://ex.test/gone", 404, html)];
    let out = collect(&cx, &pages, &[]);
    assert_eq!(out.len(), 1);
    assert!(out[0].error.as_deref().is_some_and(|e| e.contains("404")));
}

#[test]
fn page_budget_limits_laid_out_pages() {
    let html = "<html><head><title>Budget</title></head><body><p>x</p></body></html>";
    let site = MockSite::new(&[]);
    let rt = runtime();
    let options = AuditOptions {
        max_render_pages: 1,
        ..AuditOptions::offline()
    };
    let cx = ProbeCx {
        max_pages: 50,
        rt: rt.handle(),
        backend: &site,
        start: "https://ex.test/a",
        origin: ORIGIN,
        options: &options,
    };
    let pages = vec![
        page("https://ex.test/a", 200, html),
        page("https://ex.test/b", 200, html),
    ];
    let out = collect(&cx, &pages, &[]);
    assert!(out[0].error.is_none());
    assert!(out[1]
        .error
        .as_deref()
        .is_some_and(|e| e.contains("max_render_pages")));
}

#[test]
fn rendered_html_is_used_when_the_page_ran() {
    let static_html = "<html><head><title>Static</title></head><body><p>static</p></body></html>";
    let rendered_html =
        "<html><head><title>Rendered</title></head><body><p id=\"r\">rendered</p></body></html>";
    let site = MockSite::new(&[]);
    let rt = runtime();
    let options = AuditOptions::offline();
    let cx = ProbeCx {
        max_pages: 50,
        rt: rt.handle(),
        backend: &site,
        start: "https://ex.test/a",
        origin: ORIGIN,
        options: &options,
    };
    let pages = vec![page("https://ex.test/a", 200, static_html)];
    let rendered = vec![RenderFacts {
        ran: true,
        rendered_html: rendered_html.to_string(),
        ..RenderFacts::default()
    }];
    let out = collect(&cx, &pages, &rendered);
    assert!(out[0].elements.iter().any(|e| e.id.as_deref() == Some("r")));
}

#[test]
fn malformed_html_and_css_do_not_panic() {
    let html = r#"<html><head><title>Broken <<<</title><style>a{color: }}}{{{ @media ((( ; b{</style></head>
        <body><div><p>unclosed <a href="http://[bad">x</div></span></table><img src=>
        <input type=text style="width:"><button>"#;
    let f = facts_for(
        html,
        &[("https://ex.test/bad.css", "@@@ {{{ ;;; a{color:#zz}")],
    );
    assert!(
        f.error.is_none() || f.error.as_deref().is_some_and(|e| !e.starts_with("panic")),
        "{:?}",
        f.error
    );
}

#[test]
fn renderless_collection_reports_why() {
    let html = "<html><head><title>No render</title></head><body></body></html>";
    let site = MockSite::new(&[]);
    let rt = runtime();
    let options = AuditOptions {
        render: false,
        ..AuditOptions::offline()
    };
    let cx = ProbeCx {
        max_pages: 50,
        rt: rt.handle(),
        backend: &site,
        start: "https://ex.test/a",
        origin: ORIGIN,
        options: &options,
    };
    let out = collect(&cx, &[page("https://ex.test/a", 200, html)], &[]);
    assert!(out[0].error.is_some());
    assert!(out[0].elements.is_empty());
}
