//! One case per planted content defect of the benchmark (`defects.json`). Each takes the clean
//! control page, applies the defect's own edit, and asserts the wanted code fires on a page with
//! no layout facts. The control must not fire the code.

use super::page_checks;
use super::tests::{codes, inputs, test_page, test_page_with};
use crate::seo_audit::CrawledPage;

/// The current year as the content rules read it (the same clock they use).
fn this_year() -> i32 {
    super::text::today().0
}

/// The clean control, trimmed from the benchmark's `control.html`. The footer year is `year`.
fn control(year: i32) -> String {
    format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>Frost Protection: Tools Overview Notes | Harbor Garden</title>\
         <meta name=\"description\" content=\"Everything you need to know about frost protection, explained in plain language for the home gardener.\">\
         <link rel=\"canonical\" href=\"https://example.com/control.html\">\
         </head><body>\
         <a class=\"skip-link\" href=\"#main\">Skip to main content</a>\
         <header><nav aria-label=\"Primary\"><ul><li><a href=\"/index.html\">Home</a></li><li><a href=\"/about.html\">About</a></li></ul></nav></header>\
         <main id=\"main\"><article>\
         <h1>Frost Protection: Tools Overview Notes</h1>\
         <p class=\"byline\">By <span rel=\"author\">Ana Reyes</span> &middot; Updated <time datetime=\"2026-05-19\">19 May 2026</time></p>\
         <h2>Getting started</h2>\
         <p>Many people underestimate how much preparation frost protection needs before the first planting day arrives. A well planned calendar links the tasks for this project to the weather in your region.</p>\
         <p>The cost of this project can be controlled by buying seed in bulk, sharing tools with neighbors, and reusing containers wherever possible.</p>\
         <h2>Choosing the right setup</h2>\
         <p>Neighbors who garden nearby are a useful source of advice, especially when they share details about soil and timing.</p>\
         </article></main>\
         <footer><p>&copy; {year} Harbor Garden Guides. <a href=\"/privacy.html\">Privacy</a> <a href=\"/terms.html\">Terms</a></p></footer>\
         </body></html>"
    )
}

/// The control with one `old` string replaced by `new`, the way the benchmark applies its edits.
fn planted(old: &str, new: &str) -> String {
    let page = control(this_year());
    assert!(page.contains(old), "defect edit does not apply: {old}");
    page.replacen(old, new, 1)
}

/// Codes of a single page judged alone, with no layout facts.
fn judged(html: &str) -> std::collections::BTreeSet<&'static str> {
    let page: CrawledPage = test_page("https://example.com/d/case.html", html);
    let inputs = inputs("https://example.com/", vec![page.clone()]);
    codes(&page_checks(&inputs, &page, false))
}

#[test]
fn control_fires_none_of_the_defect_codes() {
    let c = judged(&control(this_year()));
    for code in [
        "HTMLVAL_CHARSET",
        "CONTENT_BROKEN_HTML",
        "CONTENT_STALE_COPYRIGHT",
        "CONTENT_DEV_LEAKAGE",
        "CONTENT_HIDDEN_TEXT",
        "CONTENT_UNRENDERED_MARKUP",
    ] {
        assert!(!c.contains(code), "control fires {code}");
    }
}

#[test]
fn missing_meta_charset_is_reported_with_no_charset_in_the_header() {
    let html = planted("<meta charset=\"utf-8\">", "");
    let page = test_page("https://example.com/d/charset.html", &html);
    let inputs = inputs("https://example.com/", vec![page.clone()]);
    assert!(codes(&page_checks(&inputs, &page, false)).contains("HTMLVAL_CHARSET"));
}

#[test]
fn charset_only_in_the_header_is_reported_as_well() {
    // The benchmark's server sends `charset=utf-8` in the header. The incumbent warns that the
    // document itself does not declare its encoding, so the page is still reported.
    let html = planted("<meta charset=\"utf-8\">", "");
    let headers = vec![(
        "Content-Type".to_string(),
        "text/html; charset=utf-8".to_string(),
    )];
    let page = test_page_with("https://example.com/d/charset.html", 200, &html, headers);
    let inputs = inputs("https://example.com/", vec![page.clone()]);
    assert!(codes(&page_checks(&inputs, &page, false)).contains("HTMLVAL_CHARSET"));
}

#[test]
fn mis_nested_inline_tags_are_broken_html() {
    let html = planted("<footer>", "<p><b>Mismatched <i>tags</b></i></p>\n<footer>");
    assert!(judged(&html).contains("CONTENT_BROKEN_HTML"));
}

#[test]
fn unrendered_template_syntax_is_placeholder_text_not_markdown() {
    // `{{ }}` is template syntax, which the placeholder family (squirrelscan:content/placeholder-text)
    // describes. The unrendered-markup rule reads Markdown and escaped HTML only.
    let html = planted(
        "</article>",
        "<p>Price: {{ product.price }} per bed</p>\n</article>",
    );
    let c = judged(&html);
    assert!(c.contains("CONTENT_PLACEHOLDER_TEXT"));
    assert!(!c.contains("CONTENT_UNRENDERED_MARKUP"));
}

#[test]
fn stale_footer_year_is_read_through_the_copyright_entity() {
    assert!(judged(&control(2011)).contains("CONTENT_STALE_COPYRIGHT"));
    assert!(!judged(&control(this_year())).contains("CONTENT_STALE_COPYRIGHT"));
}

#[test]
fn staging_note_in_the_article_is_dev_leakage() {
    let html = planted(
        "</article>",
        "<p>Staging preview build. Internal notes: remove before launch.</p>\n</article>",
    );
    assert!(judged(&html).contains("CONTENT_DEV_LEAKAGE"));
}

#[test]
fn long_hidden_keyword_block_is_hidden_text() {
    // The benchmark plants a realistic block; the incumbent's bar is 80 characters.
    let block = "cheap loans buy now and compare cheap loans from lenders across the country today";
    assert!(block.chars().count() > 80);
    let html = planted(
        "</article>",
        &format!("<div style=\"display:none\">{block}</div>\n</article>"),
    );
    assert!(judged(&html).contains("CONTENT_HIDDEN_TEXT"));
}

#[test]
fn short_hidden_label_is_not_hidden_text() {
    let html = planted(
        "</article>",
        "<div style=\"display:none\">cheap loans buy now</div>\n</article>",
    );
    assert!(!judged(&html).contains("CONTENT_HIDDEN_TEXT"));
}

#[test]
fn staging_phrase_is_an_unpenalized_heuristic() {
    let html = planted(
        "</article>",
        "<p>Staging preview build. Internal notes: remove before launch.</p>\n</article>",
    );
    let page = test_page("https://example.com/d/case.html", &html);
    let i = inputs("https://example.com/", vec![page.clone()]);
    let found: Vec<_> = page_checks(&i, &page, false)
        .into_iter()
        .filter(|f| f.code == "CONTENT_DEV_LEAKAGE")
        .collect();
    assert!(!found.is_empty());
    assert!(found.iter().all(|f| !f.penalized));
    assert!(found.iter().any(|f| f.message.starts_with("Heuristic:")));
}
