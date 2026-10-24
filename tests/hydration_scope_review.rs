use webfold::{render, to_blocks};

fn markdown(html: &str) -> String {
    let blocks = to_blocks(html, "https://support.example/");
    render(&blocks, None, 1).0
}

#[test]
fn captured_399_keeps_visible_collection_and_suppresses_duplicate_hydration() {
    let html = include_str!("../tests/fixtures/review/live-pages/static/page-399/input.html");
    let md = markdown(html);
    assert_eq!(md.matches("# Edit existing events").count(), 1, "{md}");
    for href in [
        "5426995-how-do-i-set-when-sales-end",
        "5741431-how-can-i-change-the-price-list",
        "5775212-how-can-i-set-additional-customer-info",
    ] {
        assert!(
            md.contains(href),
            "visible collection link missing: {href}\n{md}"
        );
    }
    assert!(
        !md.contains("Welcome to More.com Ticketing Platform Support!"),
        "theme chrome leaked: {md}"
    );
    assert!(!md.contains("Български"), "language chrome leaked: {md}");
}

#[cfg(feature = "native")]
#[test]
fn next_data_reads_direct_page_fields_and_sections_but_not_nested_config() {
    let html = r#"<script id="__NEXT_DATA__" type="application/json">{
      "props":{"pageProps":{
        "title":"Supported title","headline":"Duplicate title","name":"Alias title","heading":"Heading alias",
        "content":"Direct content","articleBody":"Direct article body","body":"Direct body",
        "markdown":"Direct markdown","description":"Direct description","text":"Direct text",
        "sections":[{"heading":"Supported section","text":"Section text","summary":"Nested summary"}],
        "theme":{"headline":"Theme headline"},"intl":{"messages":{"title":"Language title","content":"Language content"}},
        "collection":{"articleSummaries":[{"title":"Unrelated article","summary":"Unrelated summary"}]}
      }},"page":"/help"
    }</script>"#;
    let md = markdown(html);
    for expected in [
        "Supported title",
        "Duplicate title",
        "Direct content",
        "Direct article body",
        "Direct body",
        "Direct markdown",
        "Direct description",
        "Direct text",
        "Supported section",
        "Section text",
    ] {
        assert!(
            md.contains(expected),
            "supported direct field missing: {expected}\n{md}"
        );
    }
    for forbidden in [
        "Theme headline",
        "Language title",
        "Language content",
        "Unrelated article",
        "Unrelated summary",
        "Nested summary",
    ] {
        assert!(
            !md.contains(forbidden),
            "nested configuration leaked: {forbidden}\n{md}"
        );
    }
}

#[cfg(not(feature = "native"))]
#[test]
fn flat_fallback_reads_direct_scalar_fields_and_rejects_pageprops_text_in_a_string() {
    let html = r#"<script id="__NEXT_DATA__" type="application/json">{"pageProps":{"title":"Fallback title","description":"Fallback description"}}</script>"#;
    let md = markdown(html);
    assert!(md.contains("Fallback title"), "{md}");
    assert!(md.contains("Fallback description"), "{md}");

    let disguised = r#"<script id="__NEXT_DATA__" type="application/json">{"note":"quoted \"pageProps\":{\"title\":\"FAKE HIDDEN TITLE\"}"}</script>"#;
    let md = markdown(disguised);
    assert!(
        !md.contains("FAKE HIDDEN TITLE"),
        "quoted metadata was treated as pageProps: {md}"
    );

    let nested = r#"<script id="__NEXT_DATA__" type="application/json">{"theme":{"pageProps":{"title":"THEME TITLE"}}}</script>"#;
    let md = markdown(nested);
    assert!(
        !md.contains("THEME TITLE"),
        "nested metadata was treated as pageProps: {md}"
    );

    for invalid in [
        r#"{"pageProps":null,"theme":{"title":"BAD LATER OBJECT"}}"#,
        r#"{"pageProps":"#,
    ] {
        let html =
            format!(r#"<script id="__NEXT_DATA__" type="application/json">{invalid}</script>"#);
        assert!(
            markdown(&html).is_empty(),
            "invalid pageProps was admitted: {invalid}"
        );
    }

    let depth = 65;
    let deeply_nested = format!(
        "{{\"junk\":{}0{},\"pageProps\":{{\"title\":\"TOO DEEP\"}}}}",
        "[".repeat(depth),
        "]".repeat(depth)
    );
    let html =
        format!(r#"<script id="__NEXT_DATA__" type="application/json">{deeply_nested}</script>"#);
    assert!(
        markdown(&html).is_empty(),
        "fallback exceeded its depth bound: {deeply_nested}"
    );
}
