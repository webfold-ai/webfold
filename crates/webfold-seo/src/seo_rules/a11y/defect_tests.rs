//! One case per planted a11y defect of the benchmark (`defects.json`). Each takes the clean
//! control page, applies the defect's own edit, and asserts the wanted code fires on the page
//! with no layout facts (the pages past the layout limit). The control must not fire the code.
//! The laid-out cases repeat the markup defects with an engine run on the page.

use std::collections::HashSet;

use super::page_checks;
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};
use crate::seo_probe::layoutfacts::LayoutFacts;
use crate::seo_rules::Probes;

const CONTROL_SKIP: &str = "<a class=\"skip-link\" href=\"#main\">Skip to main content</a>\n";
const CONTROL_BODY: &str = "<header><nav aria-label=\"Primary\"><ul><li><a href=\"/index.html\">Home</a></li><li><a href=\"/about.html\">About</a></li></ul></nav></header><main id=\"main\"><article><h1>Frost protection notes</h1><p>Plain text for the reader to follow.</p><form action=\"/index.html\" method=\"get\"><label for=\"q\">Search the guides</label><input id=\"q\" name=\"q\" type=\"search\"><button type=\"submit\">Search</button></form></article></main><footer><p>&copy; 2026 Harbor Garden Guides. <a href=\"/privacy.html\">Privacy</a> <a href=\"/terms.html\">Terms</a></p></footer>";

/// The clean control page: the same template as the benchmark's `control.html`, trimmed.
fn control() -> String {
    format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Frost protection notes</title></head><body>{CONTROL_SKIP}{CONTROL_BODY}</body></html>"
    )
}

/// The control with one `old` string replaced by `new`, the way the benchmark applies its edits.
fn planted(old: &str, new: &str) -> String {
    let page = control();
    assert!(page.contains(old), "defect edit does not apply: {old}");
    page.replacen(old, new, 1)
}

fn page(html: &str) -> CrawledPage {
    CrawledPage {
        url: "https://example.com/d/case.html".to_string(),
        status: 200,
        html: html.to_string(),
        ..Default::default()
    }
}

fn codes_of(findings: &[Finding]) -> HashSet<&'static str> {
    findings.iter().map(|f| f.code).collect()
}

/// Codes on a page with no layout facts.
fn unrendered(html: &str) -> HashSet<&'static str> {
    let inputs = SiteInputs::default();
    codes_of(&page_checks(&inputs, &page(html), true))
}

/// Codes on a page the engine laid out (its facts carry an engine run).
fn laid_out(html: &str) -> HashSet<&'static str> {
    let p = page(html);
    let inputs = SiteInputs {
        pages: vec![p.clone()],
        probes: Probes {
            layout: vec![LayoutFacts {
                a11y_rules_run: vec!["name-role-value".to_string()],
                ..Default::default()
            }],
            ..Default::default()
        },
        ..Default::default()
    };
    codes_of(&page_checks(&inputs, &p, true))
}

#[test]
fn control_fires_none_of_the_defect_codes() {
    let c = unrendered(&control());
    for code in [
        "A11Y_WCAG_CONTRAST_MINIMUM",
        "A11Y_FOCUS_OUTLINE_REMOVED",
        "A11Y_SKIP_LINK",
        "A11Y_BUTTON_NAME",
        "A11Y_ARIA_VALID",
        "A11Y_ARIA_HIDDEN_FOCUSABLE",
        "A11Y_AXE_LANGUAGE",
        "A11Y_TABINDEX_POSITIVE",
    ] {
        assert!(!c.contains(code), "control fires {code}");
    }
    assert!(!laid_out(&control()).contains("A11Y_BUTTON_NAME"));
}

#[test]
fn low_contrast_text_is_judged_from_inline_styles_without_layout() {
    let html = planted(
        "</article>",
        "<p style=\"color:#eeeeee;background-color:#ffffff\">Low contrast sentence used to test colour contrast.</p>\n</article>",
    );
    assert!(unrendered(&html).contains("A11Y_WCAG_CONTRAST_MINIMUM"));
    // Dark-on-light text with enough contrast does not fire.
    let ok = planted(
        "</article>",
        "<p style=\"color:#222222;background-color:#ffffff\">Readable sentence.</p>\n</article>",
    );
    assert!(!unrendered(&ok).contains("A11Y_WCAG_CONTRAST_MINIMUM"));
}

#[test]
fn removed_focus_outline_is_read_from_the_page_stylesheet() {
    let html = planted(
        "</head>",
        "<style>a:focus,button:focus{outline:none}</style>\n</head>",
    );
    assert!(unrendered(&html).contains("A11Y_FOCUS_OUTLINE_REMOVED"));
    // A replacement focus style on the same selectors clears the removal.
    let replaced = planted(
        "</head>",
        "<style>a:focus,button:focus{outline:none}a:focus{box-shadow:0 0 0 3px #00f}</style>\n</head>",
    );
    assert!(!unrendered(&replaced).contains("A11Y_FOCUS_OUTLINE_REMOVED"));
}

#[test]
fn missing_skip_link_fires_on_a_page_without_one() {
    let html = planted(CONTROL_SKIP, "");
    assert!(unrendered(&html).contains("A11Y_SKIP_LINK"));
    assert!(unrendered(&html).contains("A11Y_SQ_SKIP_LINK"));
    assert!(!unrendered(&control()).contains("A11Y_SKIP_LINK"));
}

#[test]
fn button_without_a_name_fires_with_and_without_layout() {
    let html = planted(
        "<button type=\"submit\">Search</button>",
        "<button type=\"submit\"><svg width=\"16\" height=\"16\" viewBox=\"0 0 16 16\" aria-hidden=\"true\"><path d=\"M0 0h16v16H0z\"/></svg></button>",
    );
    assert!(unrendered(&html).contains("A11Y_BUTTON_NAME"));
    assert!(unrendered(&html).contains("A11Y_SQ_BUTTON_NAME"));
    assert!(laid_out(&html).contains("A11Y_BUTTON_NAME"));
}

#[test]
fn invalid_aria_role_fires_with_and_without_layout() {
    let html = planted(
        "</article>",
        "<div role=\"buton\">Not a real role</div>\n</article>",
    );
    assert!(unrendered(&html).contains("A11Y_ARIA_VALID"));
    assert!(unrendered(&html).contains("A11Y_SQ_ARIA_ROLES"));
    assert!(laid_out(&html).contains("A11Y_ARIA_VALID"));
}

#[test]
fn focusable_skip_link_inside_aria_hidden_fires_with_and_without_layout() {
    let html = planted(
        "<a class=\"skip-link\" href=\"#main\">",
        "<a class=\"skip-link\" href=\"#main\" aria-hidden=\"true\">",
    );
    assert!(unrendered(&html).contains("A11Y_ARIA_HIDDEN_FOCUSABLE"));
    assert!(unrendered(&html).contains("A11Y_SQ_ARIA_HIDDEN_FOCUS"));
    assert!(laid_out(&html).contains("A11Y_ARIA_HIDDEN_FOCUSABLE"));
}

#[test]
fn invalid_html_lang_is_the_html_lang_check_not_the_element_check() {
    // The benchmark plants the value on <html>. The incumbents' element-level valid-lang checks
    // skip <html> (seomator:a11y-valid-lang-element is `[lang]:not(html)`), so the html-level
    // check is the one that fires.
    let html = planted("<html lang=\"en\">", "<html lang=\"english please\">");
    let c = unrendered(&html);
    assert!(c.contains("A11Y_AXE_LANGUAGE"));
    assert!(c.contains("A11Y_SQ_HTML_LANG_VALID"));
    assert!(!c.contains("A11Y_VALID_LANG_ELEMENT"));
    // The same invalid value on an inner element is the element-level check.
    let inner = planted("<p>Plain", "<p lang=\"english please\">Plain");
    assert!(unrendered(&inner).contains("A11Y_VALID_LANG_ELEMENT"));
}

#[test]
fn positive_tabindex_fires_on_the_planted_skip_link() {
    let html = planted(
        "<a class=\"skip-link\"",
        "<a tabindex=\"5\" class=\"skip-link\"",
    );
    assert!(unrendered(&html).contains("A11Y_TABINDEX_POSITIVE"));
    assert!(unrendered(&html).contains("A11Y_SQ_TABINDEX"));
    assert!(laid_out(&html).contains("A11Y_TABINDEX_POSITIVE"));
}
