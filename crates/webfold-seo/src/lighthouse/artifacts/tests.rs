//! Offline tests of `gather`: a site built by hand with every collector's facts, a page that was
//! not rendered, the out-of-range and not-fetched errors, and one end-to-end run of `lighthouse::run`.

use super::super::{FormFactor, Settings};
use super::*;
use crate::seo_audit::{CrawledPage, SiteInputs};
use crate::seo_probe::layoutfacts::{
    AboveFoldBlock, AnimationFact, CssFacts, DoctypeFact, FontFaceFact, FormBoxFact, ImageBoxFact,
    InputFact, LargestFact, LayoutFacts, Rect, SheetFact, ViewportFacts,
};
use crate::seo_probe::linkscan::{AssetFact, Hop, ImageFact, LinkScanFacts, RedirectChain};
use crate::seo_probe::net::NetFacts;
use crate::seo_probe::render::{ConsoleEntry, RenderFacts, ScriptRun, TaskFact};
use crate::seo_probe::vitals::VitalsFacts;
use crate::seo_rules::Probe;
use crate::seo_rules::Probes;

const HERO: &str = "https://site.test/hero.jpg";
const SITE_CSS: &str = "https://site.test/site.css";
const APP_JS: &str = "https://site.test/app.js";
const GTM: &str = "https://www.googletagmanager.com/gtm.js";
const FONT: &str = "https://site.test/fonts/inter.woff2";
const JQUERY: &str = "https://site.test/lib/jquery-3.6.0.min.js";

const HTML: &str = r#"<!DOCTYPE html>
<html lang="en"><head>
<meta charset="utf-8"><meta name="description" content="A test page">
<link rel="stylesheet" href="/site.css">
<script src="/app.js"></script>
<script src="https://www.googletagmanager.com/gtm.js" async></script>
<script src="/lib/jquery-3.6.0.min.js"></script>
</head><body>
<h1>Hello</h1>
<img class="hero" src="/hero.jpg" width="800" height="400" alt="Hero">
<img src="/logo.png" alt="">
<img src="http://plain.site.test/pic.png" alt="Pic">
<a href="/about" onclick="go()">About</a>
<iframe src="/frame.html" title="Frame"></iframe>
<form action="/search"><input name="q" type="search" id="q"></form>
</body></html>"#;

fn sheet_fact() -> SheetFact {
    SheetFact {
        url: SITE_CSS.to_string(),
        status: 200,
        bytes: 300,
        imports: Vec::new(),
        note: None,
        content: Some("@font-face { font-family: Inter; src: url(/fonts/inter.woff2); font-display: swap; } h1 { color: red; }".to_string()),
        inline: false,
        media: None,
        in_head: true,
        unused_bytes: Some(40),
        render_blocking: true,
    }
}

fn asset(url: &str, kind: &'static str, bytes: u64) -> AssetFact {
    AssetFact {
        page: "https://site.test/".to_string(),
        kind,
        url: url.to_string(),
        status: 200,
        final_url: url.to_string(),
        content_type: Some(match kind {
            "stylesheet" => "text/css; charset=utf-8".to_string(),
            "script" => "application/javascript".to_string(),
            "font" => "font/woff2".to_string(),
            _ => "image/jpeg".to_string(),
        }),
        content_length: Some(bytes),
        body_bytes: bytes,
        protocol: Some("h2".to_string()),
        start_ms: Some(0.0),
        ttfb_ms: Some(20.0),
        duration_ms: Some(30.0),
        headers: vec![("cache-control".to_string(), "max-age=60".to_string())],
        ..AssetFact::default()
    }
}

/// A page with a stylesheet, two scripts (one third-party), three images (one the LCP image and
/// one plain-http), a font, a redirect to the page, a console error, and a cookie without SameSite.
fn site(rendered: bool, laid_out: bool) -> SiteInputs {
    let page = CrawledPage {
        url: "http://site.test/".to_string(),
        status: 200,
        html: HTML.to_string(),
        headers: vec![
            (
                "content-type".to_string(),
                "text/html; charset=utf-8".to_string(),
            ),
            (
                "set-cookie".to_string(),
                "sid=abc123secret; Path=/".to_string(),
            ),
            (
                "link".to_string(),
                "</site.css>; rel=preload; as=style".to_string(),
            ),
        ],
        fetch_ms: 120,
        final_url: Some("https://site.test/".to_string()),
        protocol: Some("h2".to_string()),
        ttfb_ms: Some(40),
        ..CrawledPage::default()
    };
    let mut assets = vec![
        asset(SITE_CSS, "stylesheet", 300),
        asset(APP_JS, "script", 900),
        asset(GTM, "script", 2000),
        asset(HERO, "image", 40_000),
        asset("https://site.test/logo.png", "image", 2_000),
        asset("http://plain.site.test/pic.png", "image", 1_000),
        asset(FONT, "font", 12_000),
        asset(
            "https://site.test/lib/jquery-3.6.0.min.js",
            "script",
            30_000,
        ),
    ];
    assets[2].set_cookie =
        vec!["_ga=<redacted>; Domain=.googletagmanager.com; Path=/; SameSite=None".to_string()];
    assets[6].initiator = Some(SITE_CSS.to_string());
    let linkscan = LinkScanFacts {
        chains: vec![RedirectChain {
            start: "http://site.test/".to_string(),
            hops: vec![Hop {
                url: "http://site.test/".to_string(),
                status: 301,
                location: Some("https://site.test/".to_string()),
                kind: "http",
            }],
            final_url: "https://site.test/".to_string(),
            final_status: 200,
            loop_detected: false,
            error: None,
        }],
        assets,
        images: vec![
            ImageFact {
                url: HERO.to_string(),
                status: 200,
                bytes: 40_000,
                format: Some("jpeg"),
                natural_width: Some(1600),
                natural_height: Some(800),
                animated: Some(false),
                declared: Vec::new(),
            },
            ImageFact {
                url: "http://plain.site.test/pic.png".to_string(),
                status: 200,
                bytes: 1_000,
                format: Some("png"),
                natural_width: Some(64),
                natural_height: Some(64),
                animated: Some(false),
                declared: Vec::new(),
            },
            ImageFact {
                url: "https://site.test/logo.png".to_string(),
                status: 200,
                bytes: 2_000,
                format: Some("png"),
                natural_width: Some(200),
                natural_height: Some(200),
                animated: Some(false),
                declared: Vec::new(),
            },
        ],
        ..LinkScanFacts::default()
    };
    let render = if rendered {
        RenderFacts {
            ran: true,
            rendered_html: HTML.to_string(),
            console_entries: vec![ConsoleEntry {
                level: "error".to_string(),
                source: "console.error".to_string(),
                text: "boom".to_string(),
                url: Some("https://site.test/".to_string()),
                line: None,
            }],
            scripts: vec![
                ScriptRun {
                    url: APP_JS.to_string(),
                    is_defer: false,
                    in_head: true,
                    status: 200,
                    bytes: 900,
                    content: Some("var x = 1;".to_string()),
                    evaluate_ms: Some(12.0),
                    parser_blocking: true,
                    ..ScriptRun::default()
                },
                ScriptRun {
                    url: JQUERY.to_string(),
                    in_head: false,
                    status: 200,
                    bytes: 30_000,
                    evaluate_ms: Some(8.0),
                    parser_blocking: true,
                    ..ScriptRun::default()
                },
                ScriptRun {
                    url: GTM.to_string(),
                    is_async: true,
                    in_head: true,
                    status: 200,
                    bytes: 2000,
                    evaluate_ms: Some(30.0),
                    ..ScriptRun::default()
                },
            ],
            tasks: vec![TaskFact {
                start_ms: 5.0,
                duration_ms: 30.0,
                group: "scriptEvaluation",
                url: Some(APP_JS.to_string()),
                forced_reflow: false,
                clock_reads: 0,
                parse_ms: 0.0,
                ..Default::default()
            }],
            dom_content_loaded_ms: Some(50.0),
            load_ms: Some(90.0),
            unload_listener: true,
            deprecated_apis: vec!["document.write".to_string()],
            ..RenderFacts::default()
        }
    } else {
        RenderFacts::default()
    };
    let layout = if laid_out {
        LayoutFacts {
            layout_mode: "rich".to_string(),
            stylesheets: vec![sheet_fact()],
            desktop: ViewportFacts::default(),
            mobile: ViewportFacts::default(),
            images: vec![
                ImageBoxFact {
                    src: Some(HERO.to_string()),
                    selector: "img.hero".to_string(),
                    desktop: Some(Rect {
                        x: 0,
                        y: 0,
                        w: 800,
                        h: 400,
                    }),
                    mobile: Some(Rect {
                        x: 0,
                        y: 0,
                        w: 390,
                        h: 195,
                    }),
                    has_width_height_attrs: true,
                    in_viewport_desktop: true,
                    in_viewport_mobile: true,
                    lighthouse_desktop: Some(Rect {
                        x: 0,
                        y: 0,
                        w: 800,
                        h: 400,
                    }),
                    lighthouse_mobile: Some(Rect {
                        x: 0,
                        y: 0,
                        w: 390,
                        h: 195,
                    }),
                    snippet: "<img class=\"hero\" src=\"/hero.jpg\">".to_string(),
                    ..ImageBoxFact::default()
                },
                ImageBoxFact {
                    src: Some("https://site.test/logo.png".to_string()),
                    selector: "img:nth-of-type(2)".to_string(),
                    desktop: Some(Rect {
                        x: 0,
                        y: 0,
                        w: 80,
                        h: 80,
                    }),
                    mobile: Some(Rect {
                        x: 0,
                        y: 0,
                        w: 80,
                        h: 80,
                    }),
                    in_viewport_desktop: true,
                    in_viewport_mobile: true,
                    ..ImageBoxFact::default()
                },
            ],
            largest_above_fold_mobile: Some(LargestFact {
                kind: "image".to_string(),
                selector: "img.hero".to_string(),
                src: Some(HERO.to_string()),
                area: 76_050,
                snippet: "<img class=\"hero\" src=\"/hero.jpg\">".to_string(),
            }),
            above_fold_blocks: vec![
                AboveFoldBlock {
                    selector: "h1".to_string(),
                    kind: "text",
                    src: None,
                    area_mobile: 1_000,
                    area_desktop: 1_000,
                    font_family: Some("Inter".to_string()),
                },
                AboveFoldBlock {
                    selector: "img.hero".to_string(),
                    kind: "image",
                    src: Some(HERO.to_string()),
                    area_mobile: 3_000,
                    area_desktop: 3_000,
                    font_family: None,
                },
            ],
            css: CssFacts {
                font_face: vec![FontFaceFact {
                    family: "Inter".to_string(),
                    src: Some("/fonts/inter.woff2".to_string()),
                    font_display: Some("swap".to_string()),
                }],
                ..CssFacts::default()
            },
            doctype: Some(DoctypeFact {
                name: "html".to_string(),
                ..DoctypeFact::default()
            }),
            inputs: vec![InputFact {
                el_idx: 0,
                tag: "input".to_string(),
                input_type: Some("search".to_string()),
                name: Some("q".to_string()),
                id: Some("q".to_string()),
                labels: Vec::new(),
                selector: "input#q".to_string(),
                snippet: "<input name=\"q\">".to_string(),
                ..InputFact::default()
            }],
            forms: vec![FormBoxFact {
                selector: "form".to_string(),
                snippet: "<form action=\"/search\">".to_string(),
                field_count: 1,
                ..FormBoxFact::default()
            }],
            animations: vec![AnimationFact {
                selector: ".spinner".to_string(),
                snippet: "<div class=\"spinner\">".to_string(),
                animation_name: Some("spin".to_string()),
                properties: vec!["left".to_string()],
                composited: false,
            }],
            final_screenshot_mobile: Some(crate::seo_probe::layoutfacts::ScreenshotFact {
                png: vec![0x89, b'P', b'N', b'G'],
                width: 412,
                height: 823,
            }),
            final_screenshot_desktop: Some(crate::seo_probe::layoutfacts::ScreenshotFact {
                png: vec![0x89, b'P', b'N', b'G'],
                width: 1350,
                height: 940,
            }),
            axe_desktop: crate::lighthouse::artifacts::Accessibility {
                version: "webfold-axe/test".to_string(),
                ..Default::default()
            },
            axe: crate::lighthouse::artifacts::Accessibility {
                version: "webfold-axe/test".to_string(),
                // A clean page: every rule ran and passed or did not apply.
                passes: crate::lighthouse::axe::rules()
                    .iter()
                    .map(|r| r.id.to_string())
                    .collect(),
                ..Default::default()
            },
            ..LayoutFacts::default()
        }
    } else {
        LayoutFacts::default()
    };
    let vitals = VitalsFacts {
        fcp_ms: Some(150),
        lcp_ms: Some(300),
        lcp_element: Some("img.hero".to_string()),
        lcp_kind: Some("image".to_string()),
        cls: Some(0.05),
        cls_sources: vec![
            "image https://site.test/hero.jpg at y=10 px, 800 px wide, no reserved space: content below moves 200 px (impact 0.900 x distance 0.237 = 0.2130)".to_string(),
            "web font \"Inter\" has no swap, optional or fallback font-display: +0.01".to_string(),
        ],
        ..VitalsFacts::default()
    };
    let vitals = if laid_out {
        vitals
    } else {
        VitalsFacts::default()
    };
    SiteInputs {
        start_url: "http://site.test/".to_string(),
        pages: vec![page],
        robots_txt: Some("User-agent: *\nAllow: /\n".to_string()),
        probes: Probes {
            robots: Some(Probe {
                url: "https://site.test/robots.txt".to_string(),
                status: 200,
                headers: vec![("content-type".to_string(), "text/plain".to_string())],
                body: "User-agent: *\nAllow: /\n".to_string(),
            }),
            render: vec![render],
            layout: vec![layout],
            vitals: vec![vitals],
            llms_txt: Some(Probe {
                url: "https://site.test/llms.txt".to_string(),
                status: 404,
                headers: Vec::new(),
                body: String::new(),
            }),
            net: NetFacts {
                ttfb_ms: Some(40),
                server_response_ms: Some(30),
                well_known: vec![crate::seo_probe::net::WellKnownFact {
                    url: "https://site.test/.well-known/agents.json".to_string(),
                    status: 404,
                    ..Default::default()
                }],
                ..NetFacts::default()
            },
            linkscan,
            ..Probes::default()
        },
        ..SiteInputs::default()
    }
}

fn mobile() -> Settings {
    Settings {
        form_factor: FormFactor::Mobile,
        only_categories: Vec::new(),
        live_network: false,
    }
}

fn request<'a>(a: &'a Artifacts, url: &str) -> &'a NetworkRequest {
    a.network_requests
        .iter()
        .find(|r| r.url == url)
        .unwrap_or_else(|| panic!("no request for {url}"))
}

#[test]
fn the_document_and_its_redirect_come_first() {
    let a = gather(&site(true, true), 0, &mobile());
    assert!(a.error.is_none(), "{:?}", a.error);
    assert_eq!(a.url.requested_url, "http://site.test/");
    assert_eq!(a.url.main_document_url, "https://site.test/");
    let hop = &a.network_requests[0];
    assert_eq!(hop.url, "http://site.test/");
    assert_eq!(hop.status, 301);
    assert_eq!(hop.redirect_destination, Some(1));
    let doc = &a.network_requests[1];
    assert_eq!(doc.url, "https://site.test/");
    assert_eq!(doc.resource_type, ResourceType::Document);
    assert_eq!(doc.priority, Priority::VeryHigh);
    assert!(doc.first_party && doc.is_secure);
    assert_eq!(doc.start_ms, 0.0);
    assert_eq!(doc.response_headers_ms, 40.0);
    assert_eq!(doc.end_ms, 120.0);
    assert_eq!(a.viewport.inner_width, 412);
    assert!((a.viewport.device_pixel_ratio - 1.75).abs() < 1e-9);
    assert!(a
        .gaps
        .iter()
        .any(|g| g.render().starts_with("NetworkRequests:")));
}

#[test]
fn subresources_have_priority_blocking_and_entities() {
    let a = gather(&site(true, true), 0, &mobile());
    let css = request(&a, SITE_CSS);
    assert_eq!(css.resource_type, ResourceType::Stylesheet);
    assert!(css.render_blocking);
    assert_eq!(css.priority, Priority::VeryHigh);
    assert!(css.first_party);
    let app = request(&a, APP_JS);
    assert_eq!(
        app.priority,
        Priority::High,
        "a parser-blocking script in the head is High"
    );
    assert!(app.render_blocking);
    let gtm = request(&a, GTM);
    assert_eq!(gtm.priority, Priority::Low, "an async script is Low");
    assert!(!gtm.first_party);
    assert_eq!(gtm.entity.as_deref(), Some("Google Tag Manager"));
    let hero = request(&a, HERO);
    assert_eq!(hero.priority, Priority::High, "the LCP image is High");
    assert_eq!(
        request(&a, "https://site.test/logo.png").priority,
        Priority::Low
    );
    let font = request(&a, FONT);
    assert_eq!(font.resource_type, ResourceType::Font);
    assert_eq!(font.priority, Priority::High);
    let css_index = a
        .network_requests
        .iter()
        .position(|r| r.url == SITE_CSS)
        .unwrap();
    assert_eq!(
        font.initiator,
        Some(css_index),
        "a font is initiated by its stylesheet"
    );
    for r in a
        .network_requests
        .iter()
        .filter(|r| r.resource_type != ResourceType::Document)
    {
        assert!(r.start_ms >= 40.0, "{} starts before the headers", r.url);
        assert!(r.start_ms <= r.response_headers_ms && r.response_headers_ms <= r.end_ms);
    }
}

#[test]
fn observed_timings_and_visual_progress_are_on_the_navigation_clock() {
    let a = gather(&site(true, true), 0, &mobile());
    assert_eq!(a.observed.ttfb_ms, Some(40.0));
    assert_eq!(a.observed.fcp_ms, Some(150.0));
    assert_eq!(
        a.observed.load_ms,
        Some(210.0),
        "the render starts at the document's end"
    );
    assert_eq!(a.observed.dom_content_loaded_ms, Some(170.0));
    assert_eq!(a.main_thread_tasks[0].start_ms, 125.0);
    let vp = &a.observed.visual_progress;
    assert!(!vp.is_empty());
    assert!(vp.windows(2).all(|w| w[0].0 <= w[1].0 && w[0].1 <= w[1].1));
    assert!((vp.last().unwrap().1 - 1.0).abs() < 1e-9);
}

#[test]
fn trace_elements_name_the_lcp_image_and_its_request() {
    let a = gather(&site(true, true), 0, &mobile());
    let lcp = a.trace_elements.lcp.as_ref().expect("an LCP element");
    assert_eq!(lcp.selector, "img.hero");
    assert_eq!(lcp.kind, "image");
    let hero_index = a
        .network_requests
        .iter()
        .position(|r| r.url == HERO)
        .unwrap();
    assert_eq!(lcp.request, Some(hero_index));
    assert!(lcp.discoverable_in_html);
    assert!(!lcp.lazy_loaded && !lcp.fetch_priority_high);
    assert_eq!(a.trace_elements.layout_shifts.len(), 2);
    assert_eq!(a.trace_elements.layout_shifts[0].cause, "unsized-image");
    assert!((a.trace_elements.layout_shifts[0].score - 0.213).abs() < 1e-9);
    assert_eq!(a.trace_elements.layout_shifts[1].cause, "web-font");
    assert_eq!(a.trace_elements.non_composited_animations.len(), 1);
}

#[test]
fn markup_elements_and_images_are_filled() {
    let a = gather(&site(true, true), 0, &mobile());
    assert!(a.doctype.as_ref().is_some_and(|d| d.name == "html"));
    assert!(a
        .meta_elements
        .iter()
        .any(|m| m.name.as_deref() == Some("description")));
    assert!(a
        .link_elements
        .iter()
        .any(|l| l.rel == "stylesheet" && l.source == "head"));
    assert!(a
        .link_elements
        .iter()
        .any(|l| l.source == "headers" && l.as_attr.as_deref() == Some("style")));
    let about = a
        .anchor_elements
        .iter()
        .find(|x| x.raw_href == "/about")
        .unwrap();
    assert_eq!(about.href, "https://site.test/about");
    assert!(about.listeners.contains(&"click".to_string()));
    assert_eq!(a.iframe_elements.len(), 1);
    let hero = a.image_elements.iter().find(|i| i.src == HERO).unwrap();
    assert_eq!(hero.natural_width, Some(1600));
    assert_eq!(hero.attribute_width.as_deref(), Some("800"));
    assert_eq!(hero.displayed_width, 390);
    assert_eq!(hero.mime_type.as_deref(), Some("image/jpeg"));
    assert_eq!(a.inputs.len(), 1);
    assert_eq!(a.inputs[0].labels.len(), 0);
    assert!(a.dom_stats.total_body_elements > 5);
    assert!(a.dom_stats.max_depth >= 3);
}

#[test]
fn scripts_stylesheets_fonts_and_stacks() {
    let a = gather(&site(true, true), 0, &mobile());
    assert_eq!(a.scripts.len(), 3);
    let app = a.scripts.iter().find(|s| s.url == APP_JS).unwrap();
    assert_eq!(app.evaluate_ms, Some(12.0));
    assert!(app.first_party && app.in_head);
    assert!(!a.scripts.iter().find(|s| s.url == GTM).unwrap().first_party);
    let css = a.stylesheets.iter().find(|s| s.url == SITE_CSS).unwrap();
    assert_eq!(css.unused_bytes, Some(40));
    assert!(css.render_blocking);
    assert_eq!(a.font_faces.len(), 1);
    assert!(a.font_faces[0].loaded, "the font was requested during load");
    assert!(a
        .stacks
        .iter()
        .any(|s| s.id == "jquery" && s.version.as_deref() == Some("3.6.0") && s.detector == "js"));
    assert!(a.feature_usage.is_empty() || a.feature_usage.iter().all(|f| !f.is_empty()));
}

#[test]
fn inspector_issues_show_mixed_content_cookies_and_deprecations() {
    let a = gather(&site(true, true), 0, &mobile());
    let issues = &a.inspector_issues;
    assert!(issues
        .mixed_content
        .iter()
        .any(|m| m.url.as_deref() == Some("http://plain.site.test/pic.png")));
    assert!(
        !issues
            .mixed_content
            .iter()
            .any(|m| m.url.as_deref() == Some("http://site.test/")),
        "a redirect hop is not mixed content"
    );
    let sid = issues
        .cookie
        .iter()
        .find(|c| c.cookie_name.as_deref() == Some("sid"))
        .unwrap();
    assert_eq!(sid.kind, "CookieWithoutSameSite");
    assert!(
        !format!("{issues:?}").contains("abc123secret"),
        "a cookie value must never be copied"
    );
    assert!(issues
        .cookie
        .iter()
        .any(|c| c.kind == "SameSiteNoneWithoutSecure"));
    assert!(issues
        .third_party_cookies
        .iter()
        .any(|c| c.cookie_name.as_deref() == Some("_ga")));
    assert_eq!(issues.deprecation.len(), 1);
    assert!(issues.blocked_by_response.is_empty());
    assert!(a
        .bf_cache_failures
        .iter()
        .any(|b| b.reason == "UnloadHandlerExistsInMainFrame"));
    assert!(a
        .console_messages
        .iter()
        .any(|c| c.level == "error" && c.text == "boom"));
    assert!(a.source_maps.is_empty());
}

#[test]
fn text_files_and_accessibility_are_read_from_probes_and_layout() {
    let a = gather(&site(true, true), 0, &mobile());
    assert_eq!(a.robots_txt.status, 200);
    assert_eq!(
        a.robots_txt.content.as_deref(),
        Some("User-agent: *\nAllow: /\n")
    );
    assert_eq!(a.accessibility.version, "webfold-axe/test");
    // The agents.json probe answered 404: the document is recorded with its status and no content.
    let ard = a
        .agent_resource_discovery
        .as_ref()
        .expect("the probe is recorded");
    assert_eq!(ard.status, 404);
    assert!(ard.content.is_none());
    assert!(a.web_mcp.tools.is_empty());
    assert_eq!(a.web_mcp.forms.len(), 1);
    assert_eq!(a.stacks.iter().filter(|s| s.id == "jquery").count(), 1);
}

#[test]
fn a_page_that_was_not_rendered_keeps_its_static_facts_and_records_the_gaps() {
    let a = gather(&site(false, false), 0, &mobile());
    assert!(a.error.is_none());
    assert!(a.rendered_html.is_empty());
    assert!(
        a.doctype.is_some(),
        "the doctype comes from the served HTML"
    );
    assert!(a
        .meta_elements
        .iter()
        .any(|m| m.name.as_deref() == Some("description")));
    assert!(a.anchor_elements.iter().any(|x| x.raw_href == "/about"));
    assert!(
        a.network_requests.iter().any(|r| r.url == APP_JS),
        "scripts are listed from the markup"
    );
    assert_eq!(
        a.scripts.len(),
        3,
        "the markup scanner finds all three script tags"
    );
    assert!(a
        .scripts
        .iter()
        .any(|s| s.url == APP_JS && s.in_head && !s.is_async));
    assert!(a.scripts.iter().any(|s| s.url == GTM && s.is_async));
    assert!(a.main_thread_tasks.is_empty());
    assert!(a.console_messages.is_empty());
    assert!(a.trace_elements.lcp.is_none());
    for name in [
        "MainThreadTasks:",
        "ConsoleMessages:",
        "BFCacheFailures:",
        "CSSUsage:",
        "Accessibility:",
        "ImageElements:",
    ] {
        assert!(
            a.gaps.iter().any(|g| g.render().starts_with(name)),
            "no gap for {name}: {:?}",
            a.gaps
        );
    }
}

#[test]
fn an_out_of_range_page_and_an_unfetched_page_are_errors() {
    let out = gather(&site(true, true), 3, &mobile());
    assert!(out
        .error
        .as_deref()
        .is_some_and(|e| e.contains("out of range")));
    let mut inputs = site(true, true);
    inputs.pages[0].status = 0;
    let unfetched = gather(&inputs, 0, &mobile());
    assert!(unfetched
        .error
        .as_deref()
        .is_some_and(|e| e.contains("not fetched")));
}

#[test]
fn the_desktop_form_factor_reads_desktop_boxes_and_records_the_axe_viewport() {
    let desktop = Settings {
        form_factor: FormFactor::Desktop,
        ..mobile()
    };
    let a = gather(&site(true, true), 0, &desktop);
    assert_eq!(a.viewport.inner_width, 1350);
    let hero = a.image_elements.iter().find(|i| i.src == HERO).unwrap();
    assert_eq!(hero.displayed_width, 800);
    assert!(!a
        .gaps
        .iter()
        .any(|g| g.render().starts_with("Accessibility:")));
}

#[test]
fn end_to_end_run_scores_the_audits_and_names_the_errors() {
    let inputs = site(true, true);
    let lhr = crate::lighthouse::run(&inputs, 0, &[], &mobile());
    let mut errors: Vec<String> = Vec::new();
    let mut scored = 0usize;
    let mut by_design: Vec<String> = Vec::new();
    let mut unscored: Vec<String> = Vec::new();
    for audit in &lhr.audits {
        match audit.score_display_mode {
            crate::lighthouse::ScoreDisplayMode::Error => errors.push(format!(
                "{}: {}",
                audit.id,
                audit.error_message.clone().unwrap_or_default()
            )),
            crate::lighthouse::ScoreDisplayMode::NotApplicable => scored += 1,
            _ if audit.score.is_some() => scored += 1,
            // Manual and Informative audits carry no score by definition - Lighthouse expects a
            // human to check the manual ones and only reports information for the informative ones -
            // so they are counted, not ignored. They are also why the scored floor moved from 143
            // (which counted four of them as not-applicable) to 136.
            crate::lighthouse::ScoreDisplayMode::Manual
            | crate::lighthouse::ScoreDisplayMode::Informative => {
                by_design.push(audit.id.to_string())
            }
            _ => unscored.push(format!("{}({:?})", audit.id, audit.score_display_mode)),
        }
    }
    println!("scored or not applicable: {scored} of {}", lhr.audits.len());
    println!(
        "Unscored by design (Manual/Informative, {}): {}",
        by_design.len(),
        by_design.join(", ")
    );
    println!(
        "Unscored with no display mode ({}): {}",
        unscored.len(),
        unscored.join(", ")
    );
    println!("Error audits ({}):", errors.len());
    for e in &errors {
        println!("  {e}");
    }
    assert!(
        unscored.is_empty(),
        "audits fell through the tally with no score, mode or error: {unscored:?}"
    );
    assert_eq!(
        scored + by_design.len() + errors.len(),
        lhr.audits.len(),
        "every audit is scored, not applicable, unscored by design, or an error"
    );
    // 146 reached when this was raised, counting four Manual audits as not-applicable; the floor is
    // that count minus the ten audits that are Manual or Informative by design.
    assert!(
        scored >= 136,
        "only {scored} audits scored or not applicable"
    );
    assert!(lhr.runtime_error.is_none(), "{:?}", lhr.runtime_error);
}

#[test]
fn end_to_end_run_gives_every_category_a_score() {
    let lhr = crate::lighthouse::run(&site(true, true), 0, &[], &mobile());
    assert_eq!(lhr.categories.len(), 5);
    for category in &lhr.categories {
        assert!(
            category.score.is_some(),
            "category {} has no score; errors: {:?}",
            category.id,
            lhr.audits
                .iter()
                .filter(|a| a.score_display_mode == crate::lighthouse::ScoreDisplayMode::Error)
                .map(|a| format!("{}: {:?}", a.id, a.error_message))
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn main_document_server_time_is_the_head_time_for_a_measured_page() {
    let mut inputs = site(true, true);
    inputs.pages[0].ttfb_ms = Some(120);
    let a = gather(&inputs, 0, &mobile());
    let doc = a
        .network_requests
        .iter()
        .filter(|r| r.resource_type == ResourceType::Document)
        .last()
        .unwrap();
    assert_eq!(doc.server_response_ms, Some(120.0));
    // Without the page's own head time the start page's network probe time is the measurement.
    inputs.pages[0].ttfb_ms = None;
    let unmeasured = gather(&inputs, 0, &mobile());
    let doc = unmeasured
        .network_requests
        .iter()
        .filter(|r| r.resource_type == ResourceType::Document)
        .last()
        .unwrap();
    assert_eq!(doc.server_response_ms, Some(40.0));
}

#[test]
fn audit_outcomes_do_not_depend_on_observed_wall_clock_timings() {
    // The host's wall clock varies from run to run. Scaling the observed fetch and head times by
    // 30% either way must leave every audit's pass or fail outcome unchanged: decisions come from
    // the simulated load.
    let outcomes = |factor: f64| {
        let mut inputs = site(true, true);
        let page = &mut inputs.pages[0];
        page.fetch_ms = (page.fetch_ms as f64 * factor).round() as u64;
        page.ttfb_ms = page.ttfb_ms.map(|t| (t as f64 * factor).round() as u64);
        let lhr = crate::lighthouse::run(&inputs, 0, &[], &mobile());
        lhr.audits
            .iter()
            .map(|a| {
                let pass = a.score.is_some_and(|s| s >= 0.9);
                (a.id, a.score_display_mode, pass)
            })
            .collect::<Vec<_>>()
    };
    let base = outcomes(1.0);
    for factor in [0.7, 1.3] {
        let perturbed = outcomes(factor);
        for (b, p) in base.iter().zip(&perturbed) {
            assert_eq!(b, p, "audit {} changed at x{factor}", b.0);
        }
    }
}

mod script_calibration {
    use crate::lighthouse::artifacts::scripts::{split_tasks, CLOCK_BOUND_READS, REFERENCE_INDEX};
    use crate::seo_probe::render::{RenderFacts, TaskFact};

    fn script(duration_ms: f64, parse_ms: f64, clock_reads: u32) -> TaskFact {
        TaskFact {
            start_ms: 10.0,
            duration_ms,
            group: "scriptEvaluation",
            url: Some("https://site.test/app.js".to_string()),
            forced_reflow: false,
            clock_reads,
            parse_ms,
            ..Default::default()
        }
    }

    fn render(index: Option<f64>, tasks: Vec<TaskFact>) -> RenderFacts {
        RenderFacts {
            benchmark_index: index,
            tasks,
            ..RenderFacts::default()
        }
    }

    #[test]
    fn execution_is_scaled_by_the_index_ratio_and_parse_is_not() {
        // 1.75 is a tenth of the reference: execution shrinks tenfold, the parse share is kept as measured.
        let r = render(Some(REFERENCE_INDEX / 10.0), vec![script(1000.0, 800.0, 0)]);
        let (tasks, cal) = split_tasks(&r, 0.0, "https://site.test/");
        let cal = cal.expect("calibrated");
        assert!((cal.factor - 0.1).abs() < 1e-9);
        assert_eq!(cal.scaled_tasks, 1);
        let parse = tasks
            .iter()
            .find(|t| t.group == "scriptParseCompile")
            .expect("parse task");
        let exec = tasks
            .iter()
            .find(|t| t.group == "scriptEvaluation")
            .expect("exec task");
        assert!((parse.duration_ms - 800.0).abs() < 1e-9);
        assert!(
            (exec.duration_ms - 20.0).abs() < 1e-9,
            "200 ms of execution times 0.1"
        );
        assert!((exec.start_ms - (10.0 + 800.0)).abs() < 1e-9);
    }

    #[test]
    fn a_script_waiting_on_the_clock_is_left_as_measured() {
        let r = render(
            Some(REFERENCE_INDEX / 10.0),
            vec![script(300.0, 0.0, CLOCK_BOUND_READS)],
        );
        let (tasks, cal) = split_tasks(&r, 0.0, "https://site.test/");
        let cal = cal.expect("calibrated");
        assert_eq!(cal.clock_bound_tasks, 1);
        assert_eq!(cal.scaled_tasks, 0);
        let exec = tasks
            .iter()
            .find(|t| t.group == "scriptEvaluation")
            .expect("exec task");
        assert!((exec.duration_ms - 300.0).abs() < 1e-9);
    }

    #[test]
    fn no_benchmark_index_means_no_calibration_and_measured_durations() {
        let r = render(None, vec![script(500.0, 100.0, 0)]);
        let (tasks, cal) = split_tasks(&r, 0.0, "https://site.test/");
        assert!(cal.is_none());
        let exec = tasks
            .iter()
            .find(|t| t.group == "scriptEvaluation")
            .expect("exec task");
        assert!((exec.duration_ms - 400.0).abs() < 1e-9);
    }

    #[test]
    fn a_load_handler_is_scripting_of_the_document() {
        // The busy loop in a `load` handler is a lifecycle task: it counts as scripting, not as "other".
        let mut task = script(1200.0, 0.0, CLOCK_BOUND_READS);
        task.group = "other";
        task.url = None;
        let r = render(Some(REFERENCE_INDEX / 10.0), vec![task]);
        let (tasks, _) = split_tasks(&r, 0.0, "https://site.test/");
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].group, "scriptEvaluation");
        assert_eq!(tasks[0].url.as_deref(), Some("https://site.test/"));
        assert!(
            (tasks[0].duration_ms - 1200.0).abs() < 1e-9,
            "clock-bound: left as measured"
        );
    }
}
