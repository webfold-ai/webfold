//! Tests for the a11y family. Each concept has a case that triggers it and one that does not.
//! The rest check the table: every row emits its code, each defect is scored once, codes are
//! unique, every incumbent is covered or explained, the scanner handles the cases the rules
//! rely on, and malformed input does not panic.

use std::collections::{HashMap, HashSet};

use super::html::parse;
use super::rules::Concept;
use super::{page_checks, COVERAGE, RULES};
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};

fn run(html: &str) -> Vec<Finding> {
    let page = CrawledPage {
        url: "https://example.com/page".to_string(),
        status: 200,
        html: html.to_string(),
        ..Default::default()
    };
    page_checks(&SiteInputs::default(), &page, true)
}

fn codes(html: &str) -> HashSet<&'static str> {
    run(html).into_iter().map(|f| f.code).collect()
}

fn hits(c: Concept, html: &str) -> Vec<String> {
    c.hits(&parse(html))
}

/// One trigger (`bad`) and one clean (`good`) case per concept.
const CASES: &[(Concept, &str, &str)] = &[
    (Concept::ButtonName, "<button></button>", "<button>Save</button>"),
    (
        Concept::IconControlName,
        r#"<svg onclick="x()"><path d="M0"/></svg>"#,
        r#"<svg onclick="x()"><title>Close</title></svg>"#,
    ),
    (Concept::LinkEmpty, r#"<a href="/x"><span></span></a>"#, r#"<a href="/x">Pricing</a>"#),
    (Concept::LinkGeneric, r#"<a href="/x">click here</a>"#, r#"<a href="/x">Pricing plans</a>"#),
    (Concept::FormLabel, r#"<form><input type="text" name="q"></form>"#, r#"<form><label for="q">Search</label><input id="q" type="text" name="q"></form>"#),
    (
        Concept::FormMultipleLabels,
        r#"<label for="q">A</label><label for="q">B</label><input id="q">"#,
        r#"<label for="q">A</label><input id="q">"#,
    ),
    (
        Concept::LabelNameMismatch,
        r#"<button aria-label="find products">Search</button>"#,
        r#"<button aria-label="Search products">Search</button>"#,
    ),
    (Concept::HeadingOrder, "<h1>a</h1><h3>b</h3>", "<h1>a</h1><h2>b</h2><h3>c</h3>"),
    (Concept::EmptyHeading, "<h2></h2>", "<h2>Title</h2>"),
    (Concept::MainLandmark, "<div>x</div>", "<main>x</main>"),
    (
        Concept::LandmarkUnique,
        r#"<nav><a href="/a">A</a></nav><nav><a href="/b">B</a></nav>"#,
        r#"<nav aria-label="Main"><a href="/a">A</a></nav><nav aria-label="Footer"><a href="/b">B</a></nav>"#,
    ),
    (
        Concept::SkipLink,
        "<body><nav><a href=\"/\">Home</a></nav><p>text</p></body>",
        "<body><a href=\"#main\">Skip to content</a><nav><a href=\"/\">Home</a></nav><main id=\"main\">x</main></body>",
    ),
    (
        Concept::TableHeaders,
        "<table><tr><td>1</td></tr></table>",
        "<table><tr><th>A</th></tr><tr><td>1</td></tr></table>",
    ),
    (
        Concept::TableCaption,
        "<table><tr><th>A</th></tr></table>",
        "<table><caption>C</caption><tr><th>A</th></tr></table>",
    ),
    (
        Concept::TableDuplicateName,
        r#"<table aria-label="Data"><tr><th>a</th></tr></table><table aria-label="data"><tr><th>b</th></tr></table>"#,
        r#"<table aria-label="Data"><tr><th>a</th></tr></table><table aria-label="Other"><tr><th>b</th></tr></table>"#,
    ),
    (
        Concept::TdHeaders,
        r#"<table><tr><th id="a">A</th><td headers="b">1</td></tr></table>"#,
        r#"<table><tr><th id="a">A</th><td headers="a">1</td></tr></table>"#,
    ),
    (
        Concept::ThDataCells,
        "<table><tr><th>A</th><th>B</th></tr><tr><th>C</th><th>D</th></tr></table>",
        "<table><tr><th>A</th><td>1</td></tr></table>",
    ),
    (Concept::VideoCaptions, r#"<video src="a.mp4" controls></video>"#, r#"<video src="a.mp4" controls><track kind="captions" src="c.vtt"></video>"#),
    (Concept::AutoplayMedia, r#"<audio autoplay src="a.mp3"></audio>"#, r#"<audio autoplay muted src="a.mp3"></audio>"#),
    (
        Concept::ZoomDisabled,
        r#"<meta name="viewport" content="width=device-width, user-scalable=no">"#,
        r#"<meta name="viewport" content="width=device-width, initial-scale=1">"#,
    ),
    (Concept::PasteBlocked, r#"<input type="password" onpaste="return false">"#, r#"<input type="password">"#),
    (Concept::AriaValidAttr, r#"<div aria-labeledby="x">"#, r#"<div aria-labelledby="x">"#),
    (Concept::AriaValidValue, r#"<div role="checkbox" aria-checked="yes">"#, r#"<div role="checkbox" aria-checked="true">"#),
    (Concept::AriaRole, r#"<div role="buton">"#, r#"<div role="button">"#),
    (Concept::AriaDeprecatedRole, r#"<ul role="directory"></ul>"#, r#"<ul role="list"></ul>"#),
    (Concept::AriaRequiredAttr, r#"<div role="checkbox">x</div>"#, r#"<div role="checkbox" aria-checked="false">x</div>"#),
    (
        Concept::AriaRequiredParent,
        r#"<div role="listitem">x</div>"#,
        "<ul><li>x</li></ul>",
    ),
    (
        Concept::AriaRequiredChildren,
        r#"<div role="list"><span>x</span></div>"#,
        r#"<div role="list"><div role="listitem">x</div></div>"#,
    ),
    (
        Concept::PresentationConflict,
        r#"<div role="presentation" aria-label="x">y</div>"#,
        r#"<div role="presentation">y</div>"#,
    ),
    (
        Concept::ImgDecorativeConflict,
        r#"<img src="a.png" alt="" aria-label="Logo">"#,
        r#"<img src="a.png" alt="">"#,
    ),
    (Concept::AriaHiddenBody, r#"<body aria-hidden="true"><p>x</p></body>"#, "<body><p>x</p></body>"),
    (
        Concept::AriaHiddenFocus,
        r#"<div aria-hidden="true"><a href="/x">x</a></div>"#,
        r#"<div aria-hidden="true"><span>x</span></div>"#,
    ),
    (Concept::CommandName, r#"<div role="menuitem"></div>"#, r#"<div role="menuitem">Open</div>"#),
    (Concept::DialogName, r#"<div role="dialog">x</div>"#, r#"<div role="dialog" aria-label="Settings">x</div>"#),
    (Concept::InputFieldName, r#"<div role="textbox"></div>"#, r#"<div role="textbox" aria-label="Search"></div>"#),
    (Concept::MeterName, r#"<meter value="2" min="0" max="10"></meter>"#, r#"<meter value="2" min="0" max="10" title="Disk"></meter>"#),
    (Concept::ProgressName, r#"<progress value="2" max="10"></progress>"#, r#"<progress value="2" max="10" aria-label="Upload"></progress>"#),
    (Concept::ToggleName, r#"<input type="checkbox">"#, r#"<label><input type="checkbox"> Agree</label>"#),
    (Concept::TooltipName, r#"<div role="tooltip"></div>"#, r#"<div role="tooltip">Saved</div>"#),
    (
        Concept::AriaTextFocusable,
        r#"<span role="text"><a href="/x">x</a></span>"#,
        r#"<span role="text">x</span>"#,
    ),
    (Concept::TreeitemName, r#"<div role="treeitem"></div>"#, r#"<div role="treeitem">Docs</div>"#),
    (Concept::InputImageAlt, r#"<input type="image" src="go.png">"#, r#"<input type="image" src="go.png" alt="Go">"#),
    (Concept::SelectName, "<select><option>a</option></select>", r#"<select aria-label="Country"><option>a</option></select>"#),
    (Concept::SvgImgAlt, r#"<svg role="img"><circle r="2"/></svg>"#, r#"<svg role="img"><title>Chart</title></svg>"#),
    (
        Concept::FrameTitle,
        r#"<iframe src="https://www.youtube.com/embed/x"></iframe>"#,
        r#"<iframe title="Video" src="https://www.youtube.com/embed/x"></iframe>"#,
    ),
    (Concept::ObjectAlt, r#"<object data="a.pdf"></object>"#, r#"<object data="a.pdf" aria-label="Report"></object>"#),
    (Concept::AxeImageAlt, r#"<img src="a.png">"#, r#"<img src="a.png" alt="A cat">"#),
    (Concept::RedundantAlt, r#"<img src="a.png" alt="image of a cat">"#, r#"<img src="a.png" alt="A cat asleep">"#),
    (
        Concept::DefinitionList,
        "<dl><span>x</span></dl>",
        "<dl><dt>a</dt><dd>b</dd></dl>",
    ),
    (Concept::Dlitem, "<div><dt>a</dt></div>", "<dl><dt>a</dt></dl>"),
    (Concept::ListStructure, "<ul><span>x</span><li>a</li></ul>", "<ul><li>a</li></ul>"),
    (Concept::ListitemParent, "<div><li>a</li></div>", "<ul><li>a</li></ul>"),
    (Concept::TabindexPositive, r#"<a href="/x" tabindex="3">x</a>"#, r#"<a href="/x" tabindex="0">x</a>"#),
    (
        Concept::AccesskeyDup,
        r#"<a href="/a" accesskey="s">a</a><button accesskey="S">b</button>"#,
        r#"<a href="/a" accesskey="s">a</a><button accesskey="h">b</button>"#,
    ),
    (Concept::DuplicateIdAll, r#"<div id="x"></div><span id="x"></span>"#, r#"<div id="x"></div><span id="y"></span>"#),
    (
        Concept::DuplicateIdFocusable,
        r#"<a id="y" href="/a">a</a><button id="y">b</button>"#,
        r#"<a id="y" href="/a">a</a><span id="y"></span>"#,
    ),
    (
        Concept::AriaIdRef,
        r#"<div aria-labelledby="missing">x</div>"#,
        r#"<h2 id="t">T</h2><div aria-labelledby="t">x</div>"#,
    ),
    (Concept::HtmlLang, "<html><body></body></html>", r#"<html lang="en"><body></body></html>"#),
    (Concept::ValidLang, r#"<span lang="english">x</span>"#, r#"<span lang="en-US">x</span>"#),
    (
        Concept::XmlLang,
        r#"<html lang="en" xml:lang="fr"><body></body></html>"#,
        r#"<html lang="en" xml:lang="en"><body></body></html>"#,
    ),
    (
        Concept::MetaRefresh,
        r#"<meta http-equiv="refresh" content="0;url=/new">"#,
        r#"<meta http-equiv="refresh" content="30">"#,
    ),
    (Concept::AutocompleteToken, r#"<input type="email" name="e">"#, r#"<input type="email" autocomplete="email">"#),
    (Concept::InputType, r#"<input type="text" name="email">"#, r#"<input type="email" name="email">"#),
    (
        Concept::IdenticalLinks,
        r#"<a href="/a">Plans</a><a href="/b">Plans</a>"#,
        r#"<a href="/a">Plans</a><a href="/a/">Plans</a>"#,
    ),
];

fn case_for(c: Concept) -> &'static str {
    CASES
        .iter()
        .find(|(k, _, _)| *k == c)
        .map_or("", |(_, bad, _)| bad)
}

#[test]
fn every_concept_has_a_case() {
    for c in Concept::ALL {
        assert!(CASES.iter().any(|(k, _, _)| k == c), "no case for {c:?}");
    }
}

#[test]
fn each_concept_triggers_on_its_bad_case() {
    for (c, bad, _) in CASES {
        assert!(!hits(*c, bad).is_empty(), "{c:?} should trigger on {bad}");
    }
}

#[test]
fn each_concept_is_clean_on_its_good_case() {
    for (c, _, good) in CASES {
        let got = hits(*c, good);
        assert!(got.is_empty(), "{c:?} should pass on {good}, got {got:?}");
    }
}

#[test]
fn every_row_emits_its_code_for_each_of_its_concepts() {
    for rule in RULES {
        for c in rule.concepts {
            let got = codes(case_for(*c));
            assert!(got.contains(rule.code), "{} missing for {c:?}", rule.code);
        }
    }
}

#[test]
fn each_defect_is_scored_by_at_most_one_row() {
    for c in Concept::ALL {
        let scored = RULES
            .iter()
            .filter(|r| r.penalized && r.concepts.contains(c))
            .count();
        assert!(scored <= 1, "{c:?} is scored by {scored} rows");
    }
}

#[test]
fn codes_are_unique_and_prefixed() {
    let mut seen = HashSet::new();
    for (_, code) in COVERAGE {
        assert!(code.starts_with("A11Y_"), "{code}");
        assert!(seen.insert(*code), "duplicate code {code}");
    }
}

#[test]
fn coverage_is_one_pair_per_row() {
    let from_rows: Vec<&str> = RULES.iter().map(|r| r.code).collect();
    let from_table: Vec<&str> = COVERAGE.iter().map(|p| p.1).collect();
    assert_eq!(from_rows, from_table);
}

/// Incumbents with no implementation, and why. Everything else must appear in COVERAGE.
const NOT_IMPLEMENTED: &[(&str, &str)] = &[
    (
        "seomator:a11y-color-contrast",
        "needs computed colours from CSS and layout",
    ),
    (
        "seomator:a11y-focus-visible",
        "needs computed focus styles, not the source",
    ),
    (
        "seomator:a11y-touch-targets",
        "needs rendered element sizes",
    ),
    (
        "squirrelscan:accessibility/color-contrast",
        "needs computed colours and background resolution",
    ),
    (
        "squirrelscan:accessibility/focus-visible",
        "needs computed focus styles",
    ),
    (
        "squirrelscan:accessibility/reduced-motion",
        "needs linked stylesheet rules, which the crawl does not fetch",
    ),
    (
        "squirrelscan:accessibility/touch-targets",
        "needs laid-out element sizes",
    ),
    (
        "squirrelscan:accessibility/autocomplete-tokens",
        "needs field purpose inference over the full autofill token table",
    ),
    (
        "squirrelscan:accessibility/link-in-text-block",
        "needs stylesheet rules for text-decoration",
    ),
];

const INCUMBENTS: &[&str] = &[
    "seomator:a11y-aria-labels",
    "seomator:a11y-color-contrast",
    "seomator:a11y-focus-visible",
    "seomator:a11y-form-labels",
    "seomator:a11y-heading-order",
    "seomator:a11y-landmark-regions",
    "seomator:a11y-link-text",
    "seomator:a11y-skip-link",
    "seomator:a11y-table-headers",
    "seomator:a11y-touch-targets",
    "seomator:a11y-video-captions",
    "seomator:a11y-zoom-disabled",
    "seomator:a11y-axe-names",
    "seomator:a11y-axe-landmarks",
    "seomator:a11y-axe-keyboard",
    "seomator:a11y-axe-tables",
    "seomator:a11y-axe-lists",
    "seomator:a11y-axe-media",
    "seomator:a11y-axe-frames",
    "seomator:a11y-axe-aria",
    "seomator:a11y-axe-language",
    "seomator:a11y-axe-other",
    "seomator:a11y-iframe-title",
    "seomator:a11y-object-alt",
    "seomator:a11y-empty-heading",
    "seomator:a11y-input-image-alt",
    "seomator:a11y-main-landmark",
    "seomator:a11y-list-structure",
    "seomator:a11y-duplicate-id",
    "seomator:a11y-tabindex-positive",
    "seomator:a11y-accesskey-unique",
    "seomator:a11y-form-multiple-labels",
    "seomator:a11y-aria-valid",
    "seomator:a11y-aria-hidden-focusable",
    "seomator:a11y-svg-img-alt",
    "seomator:a11y-presentation-role-conflict",
    "seomator:a11y-valid-lang-element",
    "seomator:a11y-redundant-alt",
    "seomator:a11y-table-caption",
    "seomator:a11y-identical-links-purpose",
    "seomator:a11y-label-name-mismatch",
    "seomator:a11y-button-name",
    "seomator:a11y-autocomplete",
    "seomator:a11y-xml-lang-mismatch",
    "seomator:a11y-aria-hidden-body",
    "seomator:a11y-aria-required",
    "squirrelscan:accessibility/skip-link",
    "squirrelscan:accessibility/aria-labels",
    "squirrelscan:accessibility/form-labels",
    "squirrelscan:accessibility/color-contrast",
    "squirrelscan:accessibility/focus-visible",
    "squirrelscan:accessibility/reduced-motion",
    "squirrelscan:accessibility/touch-targets",
    "squirrelscan:accessibility/landmark-regions",
    "squirrelscan:accessibility/heading-order",
    "squirrelscan:accessibility/link-text",
    "squirrelscan:accessibility/table-headers",
    "squirrelscan:accessibility/video-captions",
    "squirrelscan:accessibility/zoom-disabled",
    "squirrelscan:accessibility/paste-inputs",
    "squirrelscan:accessibility/aria-valid-attr",
    "squirrelscan:accessibility/aria-valid-attr-value",
    "squirrelscan:accessibility/aria-roles",
    "squirrelscan:accessibility/aria-required-attr",
    "squirrelscan:accessibility/aria-required-parent",
    "squirrelscan:accessibility/aria-required-children",
    "squirrelscan:accessibility/aria-allowed-attr",
    "squirrelscan:accessibility/aria-hidden-body",
    "squirrelscan:accessibility/aria-hidden-focus",
    "squirrelscan:accessibility/aria-command-name",
    "squirrelscan:accessibility/aria-dialog-name",
    "squirrelscan:accessibility/aria-input-field-name",
    "squirrelscan:accessibility/aria-meter-name",
    "squirrelscan:accessibility/aria-progressbar-name",
    "squirrelscan:accessibility/aria-toggle-field-name",
    "squirrelscan:accessibility/aria-tooltip-name",
    "squirrelscan:accessibility/aria-text",
    "squirrelscan:accessibility/aria-treeitem-name",
    "squirrelscan:accessibility/button-name",
    "squirrelscan:accessibility/input-image-alt",
    "squirrelscan:accessibility/select-name",
    "squirrelscan:accessibility/svg-img-alt",
    "squirrelscan:accessibility/frame-title",
    "squirrelscan:accessibility/object-alt",
    "squirrelscan:accessibility/definition-list",
    "squirrelscan:accessibility/dlitem",
    "squirrelscan:accessibility/list-structure",
    "squirrelscan:accessibility/listitem",
    "squirrelscan:accessibility/tabindex",
    "squirrelscan:accessibility/td-headers-attr",
    "squirrelscan:accessibility/th-has-data-cells",
    "squirrelscan:accessibility/duplicate-id-active",
    "squirrelscan:accessibility/duplicate-id-aria",
    "squirrelscan:accessibility/accesskeys",
    "squirrelscan:accessibility/empty-heading",
    "squirrelscan:accessibility/html-lang-valid",
    "squirrelscan:accessibility/valid-lang",
    "squirrelscan:accessibility/meta-refresh",
    "squirrelscan:accessibility/link-in-text-block",
    "squirrelscan:accessibility/form-field-multiple-labels",
    "squirrelscan:accessibility/autocomplete-tokens",
    "squirrelscan:accessibility/input-types",
    "squirrelscan:accessibility/landmark-one-main",
    "squirrelscan:accessibility/html-xml-lang-mismatch",
    "squirrelscan:accessibility/aria-deprecated-role",
    "squirrelscan:accessibility/image-redundant-alt",
    "squirrelscan:accessibility/identical-links-same-purpose",
    "squirrelscan:accessibility/table-duplicate-name",
    "squirrelscan:accessibility/label-content-name-mismatch",
];

#[test]
fn every_incumbent_is_covered_or_explained() {
    let covered: HashSet<&str> = COVERAGE.iter().map(|p| p.0).collect();
    let skipped: HashMap<&str, &str> = NOT_IMPLEMENTED.iter().copied().collect();
    for id in INCUMBENTS {
        let c = covered.contains(id);
        let s = skipped.contains_key(id);
        assert!(c ^ s, "{id} is covered {c} and skipped {s}");
    }
    for id in &covered {
        assert!(INCUMBENTS.contains(id), "{id} is not a known incumbent");
    }
    assert_eq!(INCUMBENTS.len(), 109);
}

#[test]
fn malformed_html_never_panics() {
    let deep = "<div>".repeat(5000);
    let cases = [
        "<",
        "<a href=\"",
        "<!--",
        "<!-- x",
        "<script>",
        "<div",
        "</",
        "</div",
        "<a href='x",
        "é<",
        "<<<>>>",
        "<table><tr><td>",
        "<ul><li>a<li>b",
        "<img alt=\"\u{1F600}",
        "&#xFFFFFFFF; &#99999999; &",
        "<svg><title>",
        "<html lang=",
        "<meta http-equiv=refresh content=\"0;url=",
        "<li><li><li>",
        "<dt><dd>",
        "<select><option>a<option>b",
        "\u{0}\u{FFFD}<\u{0}>",
        deep.as_str(),
    ];
    for c in cases {
        let _ = run(c);
    }
}

#[test]
fn implied_end_tags_close_list_items() {
    let doc = parse("<ul><li>a<li>b</ul>");
    let ul = doc.all().find(|&i| doc.tag(i) == "ul").unwrap_or(0);
    let items = doc.child_elems(ul).len();
    assert_eq!(items, 2);
}

#[test]
fn raw_text_is_not_markup() {
    let doc = parse("<script>if (a<b) x = '<div>'</script><p>x</p>");
    assert!(!doc.all().any(|i| doc.tag(i) == "div"));
    assert!(doc.all().any(|i| doc.tag(i) == "p"));
}

#[test]
fn comments_hide_markup() {
    let doc = parse("<!-- <button></button> -->");
    assert!(!doc.all().any(|i| doc.tag(i) == "button"));
}

#[test]
fn attributes_parse_quoted_unquoted_and_boolean() {
    let doc = parse(r#"<video muted controls src=a.mp4 alt='x &amp; y'>"#);
    let v = doc.all().find(|&i| doc.tag(i) == "video").unwrap_or(0);
    assert!(doc.has(v, "muted") && doc.has(v, "controls"));
    assert_eq!(doc.attr(v, "src"), Some("a.mp4"));
    assert_eq!(doc.attr(v, "alt"), Some("x & y"));
}

#[test]
fn hidden_attribute_hides_but_until_found_does_not() {
    let doc = parse(
        r#"<div hidden><button>a</button></div><div hidden="until-found"><button>b</button></div>"#,
    );
    let buttons: Vec<usize> = doc.all().filter(|&i| doc.tag(i) == "button").collect();
    assert_eq!(buttons.len(), 2);
    assert!(doc.is_hidden(buttons[0]));
    assert!(!doc.is_hidden(buttons[1]));
}

#[test]
fn submit_without_value_is_named_by_the_browser() {
    assert!(hits(Concept::ButtonName, r#"<input type="submit">"#).is_empty());
    assert!(!hits(Concept::ButtonName, r#"<input type="button">"#).is_empty());
}

#[test]
fn honeypot_inputs_in_hidden_forms_are_skipped() {
    let html = r#"<form><div aria-hidden="true"><input id="hp" name="hp"></div></form>"#;
    assert!(hits(Concept::AriaHiddenFocus, html).is_empty());
}

#[test]
fn th_under_a_row_span_has_a_data_cell_in_its_column() {
    let html = r#"<table><tr><th rowspan="2">A</th><td>1</td></tr><tr><td>2</td></tr></table>"#;
    assert!(hits(Concept::ThDataCells, html).is_empty());
}

#[test]
fn redundant_alt_matches_a_bare_file_name() {
    assert!(!hits(
        Concept::RedundantAlt,
        r#"<img src="/img/hero-banner.jpg" alt="hero-banner">"#
    )
    .is_empty());
    assert!(hits(
        Concept::RedundantAlt,
        r#"<img src="/img/hero-banner.jpg" alt="Hero banner with a sunset">"#
    )
    .is_empty());
}

#[test]
fn non_success_pages_are_not_judged() {
    let page = CrawledPage {
        url: "https://example.com/missing".to_string(),
        status: 404,
        html: "<button></button>".to_string(),
        ..Default::default()
    };
    assert!(page_checks(&SiteInputs::default(), &page, true).is_empty());
}

#[test]
fn findings_are_warnings_and_name_the_page() {
    let found = run("<button></button>");
    assert!(!found.is_empty());
    for f in &found {
        assert_eq!(f.url.as_deref(), Some("https://example.com/page"));
        assert!(matches!(f.severity, crate::seo::SignalSeverity::Warn));
    }
}

#[test]
fn a_well_formed_page_has_no_penalized_findings() {
    let html = r##"<!DOCTYPE html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1"><title>Pricing</title></head>
<body><a href="#main">Skip to content</a>
<header><nav aria-label="Primary"><ul><li><a href="/">Home</a></li><li><a href="/pricing">Pricing plans</a></li></ul></nav></header>
<main id="main"><h1>Pricing</h1><h2>Plans</h2><p>Choose a plan.</p>
<img src="/img/team.jpg" alt="The team at a whiteboard">
<form><label for="email">Email</label><input id="email" type="email" name="email" autocomplete="email"><button type="submit">Subscribe</button></form>
<table><caption>Revenue by quarter</caption><thead><tr><th scope="col">Quarter</th><th scope="col">Revenue</th></tr></thead>
<tbody><tr><td>Q3</td><td>6.8M</td></tr></tbody></table>
<dl><dt>Shipping</dt><dd>Free over 50 EUR</dd></dl></main>
<footer><nav aria-label="Legal"><a href="/privacy">Privacy policy</a></nav></footer></body></html>"##;
    let penalized: Vec<&str> = run(html)
        .into_iter()
        .filter(|f| f.penalized)
        .map(|f| f.code)
        .collect();
    assert!(penalized.is_empty(), "unexpected findings: {penalized:?}");
}
