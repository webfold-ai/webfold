//! Tests for the rules added in the second wave: external links, hreflang targets, oversized
//! images, mobile layout and parity, the web app manifest, forms and script errors, and the
//! URL and link-strength rules. Each rule has one input that triggers it and one that does not.

use super::tests::support::{has, page, run, site};
use crate::seo_probe::layoutfacts::{ImageBoxFact, LayoutFacts, OverlayFact, Rect, ViewportFacts};
use crate::seo_probe::linkscan::{
    AssetFact, ExternalLinkFact, FormFact, Hop, ImageFact, RedirectChain,
};
use crate::seo_probe::net::{ManifestFact, UaVariantFact};
use crate::seo_probe::render::RenderFacts;

fn mobile_layout() -> LayoutFacts {
    LayoutFacts {
        mobile: ViewportFacts {
            width: 390,
            height: 844,
            content_width: 390,
            content_height: 844,
        },
        ..Default::default()
    }
}

fn external(url: &str, status: u16, hops: usize, sources: &[&str]) -> ExternalLinkFact {
    ExternalLinkFact {
        url: url.into(),
        status,
        final_url: url.into(),
        hops,
        error: None,
        sources: sources.iter().map(|s| s.to_string()).collect(),
    }
}

#[test]
fn external_links_judge_status_and_redirects() {
    let mut inputs = site(vec![page("https://ex.test/", "<p>x</p>")]);
    inputs.probes.linkscan.external = vec![
        external("https://other.test/gone", 404, 0, &["https://ex.test/"]),
        external("https://other.test/moved", 200, 1, &["https://ex.test/"]),
        external("https://other.test/ok", 200, 0, &["https://ex.test/"]),
        external("https://other.test/blocked", 403, 0, &["https://ex.test/"]),
    ];
    let found = run(&inputs);
    assert!(has(&found, "LINK_EXTERNAL_BROKEN"));
    assert!(has(&found, "LINK_EXTERNAL_REDIRECT"));
    let broken: Vec<_> = found
        .iter()
        .filter(|f| f.code == "LINK_EXTERNAL_BROKEN")
        .collect();
    assert_eq!(broken.len(), 1, "403 is not reported as dead");
}

#[test]
fn external_link_with_no_source_page_is_not_reported() {
    let mut inputs = site(vec![page("https://ex.test/", "<p>x</p>")]);
    inputs.probes.linkscan.external = vec![external("https://other.test/gone", 404, 0, &[])];
    assert!(!has(&run(&inputs), "LINK_EXTERNAL_BROKEN"));
}

#[test]
fn hreflang_target_that_redirects_is_flagged() {
    let html = r#"<html lang="en"><head>
        <link rel="alternate" hreflang="en" href="https://ex.test/">
        <link rel="alternate" hreflang="fr" href="https://ex.test/fr">
        </head><body></body></html>"#;
    let mut inputs = site(vec![page("https://ex.test/", html)]);
    inputs.probes.linkscan.chains = vec![RedirectChain {
        start: "https://ex.test/fr".into(),
        hops: vec![Hop {
            url: "https://ex.test/fr".into(),
            status: 301,
            location: Some("https://ex.test/fr2".into()),
            kind: "http",
        }],
        final_url: "https://ex.test/fr2".into(),
        final_status: 200,
        loop_detected: false,
        error: None,
    }];
    assert!(has(&run(&inputs), "I18N_HREFLANG_TO_REDIRECT"));
    inputs.probes.linkscan.chains.clear();
    assert!(!has(&run(&inputs), "I18N_HREFLANG_TO_REDIRECT"));
}

#[test]
fn x_default_sharing_a_language_url_and_multi_language_urls() {
    let shared = r#"<link rel="alternate" hreflang="en" href="https://ex.test/">
        <link rel="alternate" hreflang="x-default" href="https://ex.test/">"#;
    assert!(has(
        &run(&site(vec![page("https://ex.test/", shared)])),
        "I18N_HREFLANG_XDEFAULT_SHARED"
    ));
    let two_langs = r#"<link rel="alternate" hreflang="en" href="https://ex.test/x">
        <link rel="alternate" hreflang="en-gb" href="https://ex.test/x">"#;
    assert!(has(
        &run(&site(vec![page("https://ex.test/", two_langs)])),
        "I18N_HREFLANG_URL_MULTI_LANG"
    ));
    let clean = r#"<link rel="alternate" hreflang="en" href="https://ex.test/">
        <link rel="alternate" hreflang="fr" href="https://ex.test/fr">"#;
    let found = run(&site(vec![page("https://ex.test/", clean)]));
    assert!(!has(&found, "I18N_HREFLANG_XDEFAULT_SHARED"));
    assert!(!has(&found, "I18N_HREFLANG_URL_MULTI_LANG"));
}

#[test]
fn oversized_image_is_judged_against_its_modelled_box() {
    let url = "https://ex.test/big.jpg";
    let mut inputs = site(vec![page(
        "https://ex.test/",
        "<img src=\"/big.jpg\" alt=\"a\">",
    )]);
    let layout = LayoutFacts {
        images: vec![ImageBoxFact {
            src: Some(url.into()),
            desktop: Some(Rect {
                x: 0,
                y: 0,
                w: 100,
                h: 100,
            }),
            ..Default::default()
        }],
        ..mobile_layout()
    };
    inputs.probes.layout = vec![layout];
    let image = |w: u32, h: u32, bytes: u64| ImageFact {
        url: url.into(),
        status: 200,
        bytes,
        format: Some("jpeg"),
        natural_width: Some(w),
        natural_height: Some(h),
        animated: None,
        declared: Vec::new(),
    };
    inputs.probes.linkscan.images = vec![image(3000, 2000, 900_000)];
    assert!(has(&run(&inputs), "IMG_OVERSIZED_DELIVERY"));
    inputs.probes.linkscan.images = vec![image(200, 200, 9_000)];
    assert!(!has(&run(&inputs), "IMG_OVERSIZED_DELIVERY"));
}

#[test]
fn small_text_and_horizontal_scroll_read_the_mobile_layout() {
    let mut inputs = site(vec![page("https://ex.test/", "<p>x</p>")]);
    let layout = LayoutFacts {
        base_font_px_mobile: Some(12.0),
        mobile: ViewportFacts {
            width: 390,
            height: 844,
            content_width: 620,
            content_height: 844,
        },
        fixed_overlays: vec![OverlayFact {
            selector: "div.modal".into(),
            viewport_coverage: 0.8,
        }],
        ..Default::default()
    };
    inputs.probes.layout = vec![layout];
    let found = run(&inputs);
    assert!(has(&found, "MOBILE_FONT_SIZE_SMALL"));
    assert!(has(&found, "MOBILE_HORIZONTAL_SCROLL"));
    assert!(has(&found, "MOBILE_INTERSTITIAL"));

    inputs.probes.layout = vec![LayoutFacts {
        base_font_px_mobile: Some(16.0),
        ..mobile_layout()
    }];
    let clean = run(&inputs);
    assert!(!has(&clean, "MOBILE_FONT_SIZE_SMALL"));
    assert!(!has(&clean, "MOBILE_HORIZONTAL_SCROLL"));
}

#[test]
fn mobile_parity_compares_the_two_start_page_renders() {
    let mut inputs = site(vec![page("https://ex.test/", "<p>x</p>")]);
    inputs.probes.net.ua_variants = vec![
        UaVariantFact {
            agent: "Desktop Chrome".into(),
            status: 200,
            title: "Home".into(),
            word_count: 300,
            link_count: 20,
            ..Default::default()
        },
        UaVariantFact {
            agent: "Mobile Safari".into(),
            status: 200,
            title: "Home mobile".into(),
            word_count: 100,
            link_count: 20,
            ..Default::default()
        },
    ];
    let found = run(&inputs);
    assert!(has(&found, "MOBILE_PARITY_TITLE"));
    assert!(has(&found, "MOBILE_PARITY_CONTENT"));
    assert!(!has(&found, "MOBILE_PARITY_LINKS"));
    inputs.probes.net.ua_variants[1].title = "Home".into();
    inputs.probes.net.ua_variants[1].word_count = 290;
    assert!(!has(&run(&inputs), "MOBILE_PARITY_TITLE"));
    assert!(!has(&run(&inputs), "MOBILE_PARITY_CONTENT"));
}

#[test]
fn separate_mobile_url_must_point_back() {
    let html = r#"<link rel="alternate" media="only screen and (max-width: 640px)" href="https://m.ex.test/">"#;
    let mut mobile = page("https://m.ex.test/", "<p>m</p>");
    mobile.analysis.canonical = Some("https://m.ex.test/".into());
    let inputs = site(vec![page("https://ex.test/", html), mobile]);
    assert!(has(&run(&inputs), "MOBILE_SEPARATE_URL"));

    let mut back = page("https://m.ex.test/", "<p>m</p>");
    back.analysis.canonical = Some("https://ex.test/".into());
    let ok = site(vec![page("https://ex.test/", html), back]);
    assert!(!has(&run(&ok), "MOBILE_SEPARATE_URL"));
}

#[test]
fn web_app_manifest_broken_and_incomplete() {
    let mut inputs = site(vec![page("https://ex.test/", "<p>x</p>")]);
    inputs.probes.net.manifest = Some(ManifestFact {
        url: "https://ex.test/site.webmanifest".into(),
        status: 404,
        ..Default::default()
    });
    assert!(has(&run(&inputs), "MOBILE_MANIFEST_BROKEN"));

    inputs.probes.net.manifest = Some(ManifestFact {
        url: "https://ex.test/site.webmanifest".into(),
        status: 200,
        name: Some("Ex".into()),
        display: Some("standalone".into()),
        start_url: Some("/".into()),
        icons: 2,
        ..Default::default()
    });
    assert!(!has(&run(&inputs), "MOBILE_MANIFEST_BROKEN"));
    assert!(!has(&run(&inputs), "MOBILE_MANIFEST_INCOMPLETE"));

    inputs.probes.net.manifest = Some(ManifestFact {
        url: "https://ex.test/site.webmanifest".into(),
        status: 200,
        name: Some("Ex".into()),
        ..Default::default()
    });
    assert!(has(&run(&inputs), "MOBILE_MANIFEST_INCOMPLETE"));
}

#[test]
fn script_errors_and_failed_scripts_come_from_the_engine_run() {
    let mut inputs = site(vec![page("https://ex.test/", "<p>x</p>")]);
    inputs.probes.render = vec![RenderFacts {
        ran: true,
        js_errors: vec!["TypeError: menu is null".into()],
        failed_scripts: vec![("https://cdn.test/app.js".into(), 404)],
        ..Default::default()
    }];
    let found = run(&inputs);
    assert!(has(&found, "LINK_JS_ERROR"));
    assert!(has(&found, "LINK_SCRIPT_FAILED"));

    inputs.probes.render = vec![RenderFacts::default()];
    let clean = run(&inputs);
    assert!(!has(&clean, "LINK_JS_ERROR"));
    assert!(!has(&clean, "LINK_SCRIPT_FAILED"));
}

#[test]
fn forms_with_unnamed_fields_and_dead_actions() {
    let html =
        r#"<form action="/subscribe" method="post"><input type="email"><button>Go</button></form>"#;
    assert!(has(
        &run(&site(vec![page("https://ex.test/", html)])),
        "LINK_FORM_UNNAMED_FIELD"
    ));
    let no_action = r##"<form action="#"><input type="email"></form>"##;
    assert!(!has(
        &run(&site(vec![page("https://ex.test/", no_action)])),
        "LINK_FORM_UNNAMED_FIELD"
    ));

    let named = r#"<form action="/subscribe"><input name="email"></form>"#;
    let mut inputs = site(vec![page("https://ex.test/", named)]);
    inputs.probes.linkscan.forms = vec![FormFact {
        page: "https://ex.test/".into(),
        action: Some("https://ex.test/subscribe".into()),
        method: "get".into(),
        action_status: Some(404),
        has_password: false,
        input_names: vec!["email".into()],
        has_captcha_marker: false,
    }];
    assert!(has(&run(&inputs), "LINK_FORM_ACTION_DEAD"));
    inputs.probes.linkscan.forms[0].action_status = Some(200);
    assert!(!has(&run(&inputs), "LINK_FORM_ACTION_DEAD"));

    let staging = r#"<form action="https://staging.ex.test/send"><input name="q"></form>"#;
    assert!(has(
        &run(&site(vec![page("https://ex.test/", staging)])),
        "LINK_FORM_ACTION_NON_PRODUCTION"
    ));
}

#[test]
fn query_string_and_deep_path_rules() {
    let deep = site(vec![page(
        "https://ex.test/a/b/c/d/e/f",
        "<a href=\"/\">h</a>",
    )]);
    assert!(has(&run(&deep), "URL_DEPTH_DEEP"));
    let query = site(vec![page("https://ex.test/x?a=1", "<a href=\"/\">h</a>")]);
    assert!(has(&run(&query), "URL_QUERY_STRING"));
    let clean = site(vec![page("https://ex.test/x", "<a href=\"/\">h</a>")]);
    assert!(!has(&run(&clean), "URL_QUERY_STRING"));
    assert!(!has(&run(&clean), "URL_DEPTH_DEEP"));
}

#[test]
fn low_internal_count_and_low_equity_follow_the_crawl() {
    // Start page links to ten pages; P1 and P2 both link to X and to the start page.
    let mut start = String::from("<html><body>");
    for i in 1..=10 {
        start.push_str(&format!("<a href=\"/p{i}\">p{i}</a>"));
    }
    start.push_str("</body></html>");
    let mut pages = vec![page("https://ex.test/", &start)];
    for i in 1..=10 {
        let body = match i {
            1 | 2 => "<a href=\"/\">home</a><a href=\"/x\">x</a>".to_string(),
            _ => "<a href=\"/\">home</a>".to_string(),
        };
        pages.push(page(
            &format!("https://ex.test/p{i}"),
            &format!("<html><body>{body}</body></html>"),
        ));
    }
    pages.push(page(
        "https://ex.test/x",
        "<html><body><a href=\"/\">home</a></body></html>",
    ));
    let inputs = site(pages);
    let found = run(&inputs);
    assert!(has(&found, "LINK_LOW_INTERNAL_COUNT"));
    let equity: Vec<_> = found
        .iter()
        .filter(|f| f.code == "LINK_EQUITY_LOW")
        .collect();
    assert_eq!(
        equity.len(),
        1,
        "only X has two followed inbound links and a low score"
    );
    assert_eq!(equity[0].url.as_deref(), Some("https://ex.test/x"));
}

#[test]
fn broken_stylesheet_is_judged_per_page_and_script_defers_to_the_engine() {
    let mut inputs = site(vec![page("https://ex.test/", "<p>x</p>")]);
    let asset = |kind: &'static str| AssetFact {
        page: "https://ex.test/".into(),
        kind,
        url: format!("https://ex.test/{kind}"),
        status: 404,
        final_url: String::new(),
        hops: 0,
        content_type: None,
        content_length: None,
        body_bytes: 0,
        content_encoding: None,
        cache_control: None,
        etag: false,
        last_modified: false,
        same_origin: true,
        ..Default::default()
    };
    inputs.probes.linkscan.assets = vec![asset("stylesheet"), asset("script")];
    // Without a render, the link scan's status for the script is the only evidence: both count.
    let unrendered = run(&inputs);
    let listed = unrendered
        .iter()
        .find(|f| f.code == "LINK_BROKEN_RESOURCE")
        .map(|f| f.message.clone())
        .unwrap_or_default();
    assert!(
        listed.contains("/stylesheet") && listed.contains("/script"),
        "{listed}"
    );
    // When the engine ran the page, its failed-script list judges scripts instead.
    inputs.probes.render = vec![RenderFacts {
        ran: true,
        ..Default::default()
    }];
    let rendered = run(&inputs);
    let listed = rendered
        .iter()
        .find(|f| f.code == "LINK_BROKEN_RESOURCE")
        .map(|f| f.message.clone())
        .unwrap_or_default();
    assert!(
        listed.contains("/stylesheet") && !listed.contains("/script"),
        "{listed}"
    );
}

#[test]
fn crawl_cap_suppresses_isolation_findings() {
    let mut inputs = site(vec![
        page("https://ex.test/", r#"<a href="/a">a</a>"#),
        page("https://ex.test/a", r#"<a href="/">home</a>"#),
        page("https://ex.test/lost", r#"<a href="/">home</a>"#),
    ]);
    assert!(has(&run(&inputs), "LINK_ORPHAN_PAGE"));
    // A capped crawl: a linked page was never fetched (not merely an alias of a crawled page).
    inputs.probes.linkscan.crawl_capped = true;
    inputs.probes.linkscan.anchors = vec![crate::seo_probe::linkscan::AnchorFact {
        page: "https://ex.test/".to_string(),
        href: "/missing".to_string(),
        text: String::new(),
        rel: Vec::new(),
        target: Some("https://ex.test/missing".to_string()),
        is_internal: true,
        in_nav: false,
        in_footer: false,
        in_main: true,
        has_onclick: false,
        aria_label: None,
        title: None,
        wraps_image_alt: None,
    }];
    assert!(!has(&run(&inputs), "LINK_ORPHAN_PAGE"));
}

#[test]
fn rendered_aspect_ratio_must_match_the_natural_size() {
    let url = "https://ex.test/wide.jpg";
    let mut inputs = site(vec![page(
        "https://ex.test/",
        "<img src=\"/wide.jpg\" alt=\"a\">",
    )]);
    let layout = |h: i64| LayoutFacts {
        images: vec![ImageBoxFact {
            src: Some(url.into()),
            desktop: Some(Rect {
                x: 0,
                y: 0,
                w: 200,
                h,
            }),
            ..Default::default()
        }],
        ..mobile_layout()
    };
    inputs.probes.linkscan.images = vec![ImageFact {
        url: url.into(),
        status: 200,
        bytes: 5_000,
        format: Some("jpeg"),
        natural_width: Some(400),
        natural_height: Some(200),
        animated: None,
        declared: Vec::new(),
    }];
    inputs.probes.layout = vec![layout(200)];
    assert!(has(&run(&inputs), "IMG_RENDERED_ASPECT_MISMATCH"));
    inputs.probes.layout = vec![layout(100)];
    assert!(!has(&run(&inputs), "IMG_RENDERED_ASPECT_MISMATCH"));
}
