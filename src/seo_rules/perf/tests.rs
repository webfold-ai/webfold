//! Tests for the perf rules. The rules themselves are in `perf.rs`.

use super::*;
use crate::seo_rules::Probes;

fn page_with(html: &str) -> SiteInputs {
    SiteInputs {
        start_url: "https://ex.test/".to_string(),
        pages: vec![CrawledPage {
            url: "https://ex.test/".to_string(),
            status: 200,
            html: html.to_string(),
            fetch_ms: 100,
            headers: vec![("Cache-Control".to_string(), "max-age=60".to_string())],
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn with_assets(html: &str, assets: Vec<AssetProbe>, robots: Option<&str>) -> SiteInputs {
    let mut inputs = page_with(html);
    inputs.probes = Probes {
        assets,
        ..Default::default()
    };
    inputs.robots_txt = robots.map(str::to_string);
    inputs
}

fn asset(
    kind: AssetKind,
    url: &str,
    status: u16,
    headers: &[(&str, &str)],
    body: &str,
) -> AssetProbe {
    AssetProbe {
        kind,
        probe: Probe {
            url: url.to_string(),
            status,
            headers: headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            body: body.to_string(),
        },
    }
}

fn codes_of(inputs: &SiteInputs) -> Vec<(&'static str, bool)> {
    let page = &inputs.pages[0];
    page_checks(inputs, page, true)
        .iter()
        .map(|f| {
            assert!(
                matches!(f.severity, SignalSeverity::Warn | SignalSeverity::Fail),
                "{} is neither Warn nor Fail",
                f.code
            );
            (f.code, f.penalized)
        })
        .collect()
}

fn fires(inputs: &SiteInputs, code: &str) -> bool {
    codes_of(inputs).iter().any(|(c, _)| *c == code)
}

#[test]
fn html_rules_fire_and_stay_quiet() {
    let big_body = |n: usize, item: &str| format!("<body>{}</body>", item.repeat(n));
    let stylesheets = |n: usize| {
        "<head>".to_string()
            + &"<link rel=\"stylesheet\" href=\"a.css\">".repeat(n)
            + "</head><body></body>"
    };
    let font = "https://fonts.googleapis.com/css2?family=Inter";
    let cases: Vec<(&str, String, String)> = vec![
            ("PERF_DOM_LARGE", big_body(1600, "<div></div>"), big_body(3, "<div></div>")),
            ("PERF_DOM_DEEP", format!("<body>{}x", "<div>".repeat(40)), "<body><div><div><p>x</p></div></div></body>".to_string()),
            ("PERF_DOM_WIDE", format!("<body><ul>{}</ul></body>", "<li>a</li>".repeat(61)), format!("<body><ul>{}</ul></body>", "<li>a</li>".repeat(60))),
            ("PERF_PAGE_WEIGHT_LARGE", big_body(310 * KB, "x"), big_body(3, "x")),
            ("PERF_HTML_OVER_100KB", big_body(101 * KB, "x"), big_body(99 * KB, "x")),
            ("PERF_RENDER_BLOCKING_HEAD", stylesheets(4), stylesheets(2)),
            ("PERF_BLOCKING_SCRIPT_HEAD", "<head><script src=\"/a.js\"></script></head>".to_string(), "<head><script src=\"/a.js\" async></script></head>".to_string()),
            ("PERF_CSS_IMPORT_CHAIN", "<style>@import url(a.css);</style>".to_string(), "<style>/* @import url(a.css); */ a{}</style>".to_string()),
            ("PERF_FONT_DISPLAY_MISSING", "<style>@font-face{font-family:\"Foo\";src:url(a.woff2)}</style>".to_string(), "<style>@font-face{font-family:Foo;font-display:swap}</style>".to_string()),
            ("PERF_FONT_RENDER_BLOCKING", format!("<head><link rel=\"stylesheet\" href=\"{font}\"></head>"), format!("<head><link rel=\"stylesheet\" media=\"print\" href=\"{font}\"></head>")),
            ("PERF_GOOGLE_FONTS_NO_PRECONNECT", format!("<head><link rel=\"stylesheet\" href=\"{font}\"></head>"), format!("<head><link rel=\"stylesheet\" href=\"{font}\"><link rel=\"preconnect\" href=\"https://fonts.gstatic.com\"></head>")),
            ("PERF_PRECONNECT_MISSING", "<body><script src=\"https://cdn.jsdelivr.net/npm/x.js\"></script></body>".to_string(), "<head><link rel=\"preconnect\" href=\"https://cdn.jsdelivr.net\"></head><body><script src=\"https://cdn.jsdelivr.net/npm/x.js\"></script></body>".to_string()),
            ("PERF_LAZY_ABOVE_FOLD", "<body><img src=\"/a.jpg\" loading=\"lazy\" width=\"800\" height=\"600\"></body>".to_string(), "<body><img src=\"/a.jpg\"></body>".to_string()),
            ("PERF_CAROUSEL_HIDDEN_EAGER", "<body><div class=\"swiper\"><div aria-hidden=\"true\"><img src=\"/s2.jpg\"></div></div></body>".to_string(), "<body><div class=\"swiper\"><div aria-hidden=\"true\"><img src=\"/s2.jpg\" loading=\"lazy\"></div></div></body>".to_string()),
            ("PERF_LCP_NOT_PRELOADED", "<body><img src=\"/hero.jpg\" fetchpriority=\"low\" width=\"1200\" height=\"600\"></body>".to_string(), "<head><link rel=\"preload\" as=\"image\" href=\"/hero.jpg?v=2\"></head><body><img src=\"/hero.jpg\" fetchpriority=\"low\" width=\"1200\" height=\"600\"></body>".to_string()),
            ("PERF_LCP_NOT_PRIORITIZED", "<body><img src=\"/hero.jpg\" fetchpriority=\"low\" width=\"1200\" height=\"600\"></body>".to_string(), "<body><img src=\"/hero.jpg\" width=\"1200\" height=\"600\" fetchpriority=\"high\"></body>".to_string()),
            ("PERF_LEGACY_POLYFILL", "<body><script src=\"https://cdn.example.com/core-js@3/index.js\"></script></body>".to_string(), "<body><script src=\"/app.js\"></script></body>".to_string()),
            ("PERF_LEGACY_ES5_CODE", format!("<script>{}</script>", "function _classCallCheck(a){}\n".repeat(20)), format!("<script>{}</script>", "const a = 1;\n".repeat(60))),
            ("PERF_DUPLICATE_JS", "<script src=\"https://unpkg.com/jquery@3.6.0/dist/jquery.js\"></script><script src=\"https://unpkg.com/jquery@3.7.1/dist/jquery.js\"></script>".to_string(), "<script src=\"https://unpkg.com/jquery@3.6.0/dist/jquery.js\"></script>".to_string()),
            ("PERF_GIF_ANIMATION", "<body><img src=\"/a.gif\"></body>".to_string(), "<body><img src=\"/a.png\"></body>".to_string()),
            ("PERF_INLINE_JS_LARGE", format!("<script>{}</script>", "a();".repeat(50_000)), "<script>a();</script>".to_string()),
            ("PERF_INP_BLOCKING_SCRIPTS", format!("<body>{}</body>", "<script src=\"/a.js\"></script>".repeat(4)), format!("<body>{}</body>", "<script src=\"/a.js\"></script>".repeat(3))),
            ("PERF_INP_THIRD_PARTY_SCRIPTS", format!("<body>{}</body>", "<script src=\"https://www.googletagmanager.com/gtm.js\" async></script>".repeat(6)), format!("<body>{}</body>", "<script src=\"https://www.googletagmanager.com/gtm.js\" async></script>".repeat(5))),
            ("PERF_IFRAME_NO_DIMENSIONS", "<body><iframe src=\"https://maps.example.com/x\"></iframe></body>".to_string(), "<body><iframe src=\"https://maps.example.com/x\" width=\"600\" height=\"400\"></iframe></body>".to_string()),
            ("PERF_IMAGE_NO_DIMENSIONS", "<body><img src=\"/a.png\"></body>".to_string(), "<body><img src=\"/a.png\" width=\"10\" height=\"10\"></body>".to_string()),
            ("PERF_UNMINIFIED_CSS", format!("<style>{}</style>", ".a {\n  color: red;\n}\n".repeat(120)), format!("<style>{}</style>", ".a{color:red}".repeat(200))),
            ("PERF_UNMINIFIED_JS", format!("<script>{}</script>", "var a = 1;\n".repeat(300)), format!("<script>{}</script>", "var a=1;".repeat(300))),
            ("PERF_SOURCE_MAP_EXPOSED", "<script>x();\n//# sourceMappingURL=app.js.map</script>".to_string(), "<script>x();</script>".to_string()),
            ("PERF_FRAMEWORK_PAYLOAD", format!("<body><p>{}</p><script id=\"__NEXT_DATA__\" type=\"application/json\">{}</script></body>", "word ".repeat(400), "x".repeat(110_000)), "<body><p>word</p><script id=\"__NEXT_DATA__\" type=\"application/json\">{}</script></body>".to_string()),
            ("JS_STATIC_DOCUMENT_WRITE", "<script>document.write(\"<b>x</b>\")</script>".to_string(), "<script>console.log(1)</script>".to_string()),
            ("JS_STATIC_HASHBANG_URL", "<body><a href=\"#!/about\">About</a></body>".to_string(), "<body><a href=\"/about\">About</a></body>".to_string()),
        ];
    for (code, bad, good) in &cases {
        assert!(fires(&page_with(bad), code), "{code} should fire");
        assert!(!fires(&page_with(good), code), "{code} should not fire");
    }
}

#[test]
fn timing_findings_split_by_threshold() {
    let at = |ms: u64| {
        let mut i = page_with("<body>x</body>");
        i.pages[0].fetch_ms = ms;
        codes_of(&i)
    };
    assert!(at(500)
        .iter()
        .all(|(c, _)| !c.contains("TTFB") && !c.contains("RESPONSE")));
    assert_eq!(
        at(900)
            .iter()
            .filter(|(c, _)| *c == "PERF_TTFB_ESTIMATE")
            .count(),
        1
    );
    assert!(at(900).contains(&("PERF_TTFB_ESTIMATE", false)));
    assert!(at(1200).contains(&("PERF_RESPONSE_TIME_SLOW", true)));
}

#[test]
fn page_cache_headers_are_checked() {
    let mut bare = page_with("<body>x</body>");
    bare.pages[0].headers.clear();
    assert!(fires(&bare, "PERF_CACHE_HEADERS_MISSING"));
    assert!(!fires(
        &page_with("<body>x</body>"),
        "PERF_CACHE_HEADERS_MISSING"
    ));
}

#[test]
fn shell_is_an_estimate_from_word_count() {
    let mut thin =
        page_with("<body><div id=\"root\"></div><script src=\"/app.js\"></script></body>");
    assert!(codes_of(&thin).contains(&("JS_STATIC_CLIENT_RENDERED_SHELL", false)));
    thin.pages[0].analysis.word_count = 400;
    assert!(!fires(&thin, "JS_STATIC_CLIENT_RENDERED_SHELL"));
}

#[test]
fn start_page_asset_rules() {
    let big = |kind, url: &str, len: &str| asset(kind, url, 200, &[("content-length", len)], "");
    let html = "<body>x</body>";
    let cases: Vec<(&str, SiteInputs, SiteInputs)> = vec![
        (
            "PERF_CSS_FILE_LARGE",
            with_assets(
                html,
                vec![big(
                    AssetKind::Stylesheet,
                    "https://ex.test/a.css",
                    "200000",
                )],
                None,
            ),
            with_assets(
                html,
                vec![big(AssetKind::Stylesheet, "https://ex.test/a.css", "1000")],
                None,
            ),
        ),
        (
            "PERF_JS_FILE_LARGE",
            with_assets(
                html,
                vec![big(AssetKind::Script, "https://ex.test/a.js", "300000")],
                None,
            ),
            with_assets(
                html,
                vec![big(AssetKind::Script, "https://ex.test/a.js", "1000")],
                None,
            ),
        ),
        (
            "PERF_IMAGE_ENCODING",
            with_assets(
                html,
                vec![big(AssetKind::Image, "https://ex.test/a.png", "150000")],
                None,
            ),
            with_assets(
                html,
                vec![big(AssetKind::Image, "https://ex.test/a.png", "1000")],
                None,
            ),
        ),
        (
            "PERF_ASSET_TOTAL_WEIGHT",
            with_assets(
                html,
                vec![big(AssetKind::Script, "https://ex.test/a.js", "1700000")],
                None,
            ),
            with_assets(
                html,
                vec![big(AssetKind::Script, "https://ex.test/a.js", "500000")],
                None,
            ),
        ),
        (
            "PERF_ASSET_CACHE_SHORT",
            with_assets(
                html,
                vec![asset(
                    AssetKind::Script,
                    "https://ex.test/a.js",
                    200,
                    &[("cache-control", "max-age=60")],
                    "",
                )],
                None,
            ),
            with_assets(
                html,
                vec![asset(
                    AssetKind::Script,
                    "https://ex.test/a.js",
                    200,
                    &[("cache-control", "max-age=31536000")],
                    "",
                )],
                None,
            ),
        ),
        (
            "PERF_CACHE_HEADERS_MISSING",
            with_assets(
                html,
                vec![asset(
                    AssetKind::Script,
                    "https://ex.test/a.js",
                    200,
                    &[],
                    "",
                )],
                None,
            ),
            with_assets(
                html,
                vec![asset(
                    AssetKind::Script,
                    "https://ex.test/a.js",
                    200,
                    &[("expires", "x")],
                    "",
                )],
                None,
            ),
        ),
        (
            "JS_STATIC_FAILED_SUBRESOURCE",
            with_assets(
                html,
                vec![asset(
                    AssetKind::Script,
                    "https://ex.test/a.js",
                    404,
                    &[],
                    "",
                )],
                None,
            ),
            with_assets(
                html,
                vec![asset(
                    AssetKind::Script,
                    "https://ex.test/a.js",
                    200,
                    &[],
                    "",
                )],
                None,
            ),
        ),
        (
            "JS_STATIC_BLOCKED_RESOURCE",
            with_assets(
                html,
                vec![asset(
                    AssetKind::Script,
                    "https://ex.test/static/a.js",
                    200,
                    &[],
                    "",
                )],
                Some("User-agent: *\nDisallow: /static/"),
            ),
            with_assets(
                html,
                vec![asset(
                    AssetKind::Script,
                    "https://ex.test/assets/a.js",
                    200,
                    &[],
                    "",
                )],
                Some("User-agent: *\nDisallow: /static/"),
            ),
        ),
        (
            "PERF_SOURCE_MAP_EXPOSED",
            with_assets(
                html,
                vec![asset(
                    AssetKind::Script,
                    "https://ex.test/a.js",
                    200,
                    &[],
                    "x();\n//# sourceMappingURL=a.js.map",
                )],
                None,
            ),
            with_assets(
                html,
                vec![asset(
                    AssetKind::Script,
                    "https://ex.test/a.js",
                    200,
                    &[],
                    "x();",
                )],
                None,
            ),
        ),
        (
            "PERF_UNMINIFIED_CSS",
            with_assets(
                html,
                vec![asset(
                    AssetKind::Stylesheet,
                    "https://ex.test/a.css",
                    200,
                    &[],
                    &".a {\n color: red;\n}\n".repeat(200),
                )],
                None,
            ),
            with_assets(
                html,
                vec![asset(
                    AssetKind::Stylesheet,
                    "https://ex.test/a.css",
                    200,
                    &[],
                    &".a{color:red}".repeat(200),
                )],
                None,
            ),
        ),
        (
            "PERF_FONT_DISPLAY_MISSING",
            with_assets(
                html,
                vec![asset(
                    AssetKind::Stylesheet,
                    "https://ex.test/a.css",
                    200,
                    &[],
                    "@font-face{font-family:A;src:url(a.woff2)}",
                )],
                None,
            ),
            with_assets(
                html,
                vec![asset(
                    AssetKind::Stylesheet,
                    "https://ex.test/a.css",
                    200,
                    &[],
                    "@font-face{font-family:A;font-display:swap}",
                )],
                None,
            ),
        ),
        (
            "PERF_CSS_IMPORT_CHAIN",
            with_assets(
                html,
                vec![asset(
                    AssetKind::Stylesheet,
                    "https://ex.test/a.css",
                    200,
                    &[],
                    "@import url(b.css);",
                )],
                None,
            ),
            with_assets(
                html,
                vec![asset(
                    AssetKind::Stylesheet,
                    "https://ex.test/a.css",
                    200,
                    &[],
                    "a{}",
                )],
                None,
            ),
        ),
    ];
    for (code, bad, good) in &cases {
        assert!(fires(bad, code), "{code} should fire");
        assert!(!fires(good, code), "{code} should not fire");
    }
}

#[test]
fn lib_names_and_versions() {
    assert_eq!(
        lib_name("https://unpkg.com/jquery@3.6.0/dist/jquery.js"),
        ("jquery".into(), "3.6.0".into())
    );
    assert_eq!(
        lib_name("https://cdnjs.cloudflare.com/ajax/libs/jquery/3.6.0/jquery.min.js"),
        ("jquery".into(), "3.6.0".into())
    );
    assert_eq!(
        lib_name("https://ex.test/js/chart-4.2.1.min.js"),
        ("chart".into(), "4.2.1".into())
    );
    assert_eq!(
        lib_name("https://ex.test/static/app.js?v=3"),
        ("app".into(), String::new())
    );
}

#[test]
fn minify_signals() {
    assert!(unminified_css(&".a {\n color: red;\n}\n".repeat(120)));
    assert!(!unminified_css(&".a{color:red}".repeat(200)));
    assert!(unminified_js(&"var a = 1;\n".repeat(300)));
    assert!(!unminified_js(&"var a=1;".repeat(300)));
}

#[test]
fn font_blocks_read_family_and_display() {
    let faces = font_faces(
        "@font-face{font-family:'inter';font-display:swap}@font-face{font-family:serif;src:x}",
    );
    assert_eq!(
        faces,
        vec![("inter".to_string(), true), ("serif".to_string(), false)]
    );
}

#[test]
fn coverage_codes_are_listed_and_named() {
    // A code may serve several incumbents, so rows are checked as pairs. Core codes are emitted
    // outside this family and are not in CODES.
    let mut pairs = BTreeSet::new();
    let mut used = BTreeSet::new();
    for (incumbent, code) in COVERAGE {
        assert!(
            [
                "seomator:",
                "squirrelscan:",
                "rustyseo:",
                "seosmith:",
                "ansvisor:"
            ]
            .iter()
            .any(|p| incumbent.starts_with(p)),
            "{incumbent} has no known source prefix"
        );
        assert!(
            pairs.insert((*incumbent, *code)),
            "{incumbent} {code} appears twice"
        );
        used.insert(*code);
        assert!(
            CODES.contains(code) || crate::seo_rules::CORE_CODES.contains(code),
            "{code} is neither in CODES nor a core code"
        );
    }
    for code in CODES {
        assert!(
            code.starts_with("PERF_") || code.starts_with("JS_"),
            "{code} has the wrong prefix"
        );
        assert!(
            used.contains(code),
            "{code} is in CODES but no incumbent maps to it"
        );
    }
}
