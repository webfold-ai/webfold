//! Tests for the structured-data sources (JSON-LD in any markup, the rendered DOM, microdata,
//! RDFa Lite, itemref) and for the visibility rules. Each rule has an input that triggers it and
//! one that does not.

use super::page_checks;
use crate::a11y::css_path;
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};
use crate::seo_probe::layoutfacts::{ElementFact, HiddenTextFact, LayoutFacts, Rect};
use crate::seo_probe::render::RenderFacts;

const URL: &str = "https://example.test/blog/post-1";
const CTX: &str = r#""@context":"https://schema.org""#;

fn page(html: &str) -> CrawledPage {
    CrawledPage {
        url: URL.to_string(),
        status: 200,
        html: html.to_string(),
        ..Default::default()
    }
}

/// Runs the page checks on one page with optional rendered DOM and layout facts.
fn findings(html: &str, rendered: Option<&str>, layout: Option<LayoutFacts>) -> Vec<Finding> {
    let mut inputs = SiteInputs::default();
    inputs.pages.push(page(html));
    if let Some(r) = rendered {
        inputs.probes.render = vec![RenderFacts {
            ran: true,
            rendered_html: r.to_string(),
            ..Default::default()
        }];
    }
    if let Some(l) = layout {
        inputs.probes.layout = vec![l];
    }
    let p = inputs.pages[0].clone();
    page_checks(&inputs, &p, true)
}

fn codes(found: &[Finding]) -> Vec<&'static str> {
    found.iter().map(|f| f.code).collect()
}

fn has(found: &[Finding], code: &str) -> bool {
    found.iter().any(|f| f.code == code)
}

fn message(found: &[Finding], code: &str) -> String {
    found
        .iter()
        .find(|f| f.code == code)
        .map(|f| f.message.clone())
        .unwrap_or_default()
}

/// Layout facts that hide the element with `id`, with the selector the layout would report.
fn hiding(html: &str, id: &str) -> LayoutFacts {
    let doc = crate::headless::build_dom_tree(html, URL);
    // Found by its id attribute: the helper must hide exactly the element the test names.
    let idx = doc
        .elements
        .iter()
        .position(|e| e.attr("id") == Some(id))
        .expect("the fixture has an element with this id");
    LayoutFacts {
        layout_mode: "legacy".into(),
        hidden_text: vec![HiddenTextFact {
            selector: css_path(&doc, idx),
            reason: "display:none".into(),
            chars: 10,
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn jsonld(body: &str) -> String {
    format!(r#"<script type="application/ld+json">{body}</script>"#)
}

#[test]
fn jsonld_is_read_in_any_attribute_order_and_quoting() {
    let html = format!(
        "<SCRIPT Type='application/ld+json' id=x>{{{CTX},\"@type\":\"Product\",\"name\":\"W\"}}</SCRIPT>"
    );
    let found = findings(&html, None, None);
    assert!(
        has(&found, "SCHEMA_PRODUCT_FIELD_MISSING"),
        "{:?}",
        codes(&found)
    );
    assert!(!has(&found, "NO_JSON_LD"));
}

#[test]
fn jsonld_only_in_the_rendered_dom_is_flagged_and_judged() {
    let product = format!("{{{CTX},\"@type\":\"Product\",\"name\":\"W\"}}");
    let rendered = jsonld(&product);
    let found = findings("<p>plain</p>", Some(&rendered), None);
    assert!(has(&found, "SCHEMA_JSON_LD_INJECTED_BY_SCRIPT"));
    assert!(has(&found, "SCHEMA_PRODUCT_FIELD_MISSING"));
}

#[test]
fn rendered_copy_of_static_jsonld_is_not_injected_or_double_counted() {
    let product = format!("{{{CTX},\"@type\":\"Product\",\"name\":\"W\"}}");
    let html = jsonld(&product);
    // The engine reserialises the same block with different whitespace.
    let rendered = jsonld(&format!(
        "{{ {CTX}, \"@type\": \"Product\",\n \"name\": \"W\" }}"
    ));
    let found = findings(&html, Some(&rendered), None);
    assert!(!has(&found, "SCHEMA_JSON_LD_INJECTED_BY_SCRIPT"));
    let product_gaps = found
        .iter()
        .filter(|f| f.code == "SCHEMA_PRODUCT_FIELD_MISSING")
        .count();
    assert_eq!(product_gaps, 1);
}

#[test]
fn rendered_dom_without_jsonld_adds_nothing() {
    let found = findings("<p>plain</p>", Some("<p>plain</p>"), None);
    assert!(!has(&found, "SCHEMA_JSON_LD_INJECTED_BY_SCRIPT"));
}

#[test]
fn microdata_gets_the_required_field_rule() {
    let bad = r#"<div itemscope itemtype="https://schema.org/Event"><span itemprop="name">Talk</span></div>"#;
    let found = findings(bad, None, None);
    assert!(has(&found, "SCHEMA_REQUIRED_FIELD_MISSING"));
    assert!(message(&found, "SCHEMA_REQUIRED_FIELD_MISSING").contains("startDate"));

    let good = r#"<div itemscope itemtype="https://schema.org/Event">
        <span itemprop="name">Talk</span><time itemprop="startDate" datetime="2026-05-01">May</time>
        <div itemprop="location" itemscope itemtype="https://schema.org/Place"><span itemprop="name">Hall</span></div>
        </div>"#;
    assert!(!has(
        &findings(good, None, None),
        "SCHEMA_REQUIRED_FIELD_MISSING"
    ));
}

#[test]
fn microdata_faults_are_reported() {
    let outside = r#"<p itemprop="name">stray</p>"#;
    assert!(has(
        &findings(outside, None, None),
        "SCHEMA_MICRODATA_PROPERTY_OUTSIDE_ITEM"
    ));

    let relative = r#"<div itemscope itemtype="Product"><span itemprop="name">x</span></div>"#;
    assert!(has(
        &findings(relative, None, None),
        "SCHEMA_MICRODATA_ITEMTYPE_NOT_SCHEMA_URL"
    ));

    let no_type = r#"<div itemscope><span itemprop="name">x</span></div>"#;
    assert!(has(
        &findings(no_type, None, None),
        "SCHEMA_MICRODATA_ITEMSCOPE_NO_ITEMTYPE"
    ));

    let clean = r#"<div itemscope itemtype="https://schema.org/Thing"><span itemprop="name">x</span></div>"#;
    let found = findings(clean, None, None);
    assert!(!has(&found, "SCHEMA_MICRODATA_PROPERTY_OUTSIDE_ITEM"));
    assert!(!has(&found, "SCHEMA_MICRODATA_ITEMTYPE_NOT_SCHEMA_URL"));
    assert!(!has(&found, "SCHEMA_MICRODATA_ITEMSCOPE_NO_ITEMTYPE"));
}

#[test]
fn itemref_target_is_not_outside_and_its_values_join_the_item() {
    let html = r#"<div itemscope itemtype="https://schema.org/Event" itemref="when where">
        <span itemprop="name">Talk</span></div>
        <time id="when" itemprop="startDate" datetime="2026-05-01">May</time>
        <span id="where" itemprop="location">Hall</span>"#;
    let found = findings(html, None, None);
    assert!(!has(&found, "SCHEMA_MICRODATA_PROPERTY_OUTSIDE_ITEM"));
    assert!(
        !has(&found, "SCHEMA_REQUIRED_FIELD_MISSING"),
        "{:?}",
        codes(&found)
    );
}

#[test]
fn rdfa_lite_gets_the_type_and_required_field_rules() {
    let bad = r#"<div vocab="https://schema.org/" typeof="Event"><span property="name">Talk</span></div>"#;
    let found = findings(bad, None, None);
    assert!(has(&found, "SCHEMA_REQUIRED_FIELD_MISSING"));
    assert!(!has(&found, "SCHEMA_STRUCTURED_DATA_MISSING"));

    let prefixed = r#"<div prefix="schema: https://schema.org/" typeof="schema:Event">
        <span property="schema:name">Talk</span>
        <time property="schema:startDate" datetime="2026-05-01">May</time>
        <div property="schema:location" typeof="schema:Place"><span property="schema:name">Hall</span></div>
        </div>"#;
    assert!(!has(
        &findings(prefixed, None, None),
        "SCHEMA_REQUIRED_FIELD_MISSING"
    ));
}

#[test]
fn rdfa_open_graph_properties_are_not_structured_data() {
    let og =
        r#"<meta property="og:title" content="Talk"><meta property="og:type" content="article">"#;
    let found = findings(og, None, None);
    assert!(has(&found, "SCHEMA_STRUCTURED_DATA_MISSING"));
}

#[test]
fn review_text_must_be_visible_on_the_page() {
    let review = format!(
        "{{{CTX},\"@type\":\"Review\",\"reviewBody\":\"Truly the best widget ever made\",\"author\":{{\"@type\":\"Person\",\"name\":\"A\"}},\"reviewRating\":{{\"@type\":\"Rating\",\"ratingValue\":\"5\"}}}}"
    );
    let block = jsonld(&review);
    let hidden_html =
        format!("<p>Welcome</p><div id=\"r\">Truly the best widget ever made</div>{block}");
    let found = findings(&hidden_html, None, None);
    assert!(!has(&found, "SCHEMA_STRUCTURED_DATA_NOT_VISIBLE"));
    assert!(message(&found, "SCHEMA_STRUCTURED_DATA_NOT_VISIBLE").is_empty());

    let absent = format!("<p>Welcome</p>{block}");
    let found = findings(&absent, None, None);
    assert!(has(&found, "SCHEMA_STRUCTURED_DATA_NOT_VISIBLE"));
    assert!(message(&found, "SCHEMA_STRUCTURED_DATA_NOT_VISIBLE").contains("estimated"));
}

#[test]
fn review_text_hidden_by_the_layout_is_not_visible() {
    let review = format!(
        "{{{CTX},\"@type\":\"Review\",\"reviewBody\":\"Truly the best widget ever made\",\"author\":{{\"@type\":\"Person\",\"name\":\"A\"}},\"reviewRating\":{{\"@type\":\"Rating\",\"ratingValue\":\"5\"}}}}"
    );
    let html = format!(
        "<p>Welcome</p><div id=\"r\">Truly the best widget ever made</div>{}",
        jsonld(&review)
    );
    let found = findings(&html, None, Some(hiding(&html, "r")));
    assert!(
        has(&found, "SCHEMA_STRUCTURED_DATA_NOT_VISIBLE"),
        "{:?}",
        codes(&found)
    );
    assert!(!message(&found, "SCHEMA_STRUCTURED_DATA_NOT_VISIBLE").contains("estimated"));
}

#[test]
fn rating_value_hidden_by_the_layout_is_flagged() {
    let rating = format!(
        "{{{CTX},\"@type\":\"Product\",\"name\":\"Widget\",\"image\":\"i.png\",\"offers\":{{\"@type\":\"Offer\",\"price\":\"1\",\"priceCurrency\":\"USD\",\"availability\":\"InStock\"}},\"aggregateRating\":{{\"@type\":\"AggregateRating\",\"ratingValue\":\"4.8\",\"reviewCount\":\"9\"}}}}"
    );
    let html = format!(
        "<h1>Widget</h1><div id=\"s\">Rated 4.8</div>{}",
        jsonld(&rating)
    );
    let found = findings(&html, None, Some(hiding(&html, "s")));
    assert!(
        has(&found, "SCHEMA_RATING_NOT_VISIBLE"),
        "{:?}",
        codes(&found)
    );
    let shown = findings(
        &html,
        None,
        Some(LayoutFacts {
            layout_mode: "legacy".into(),
            ..Default::default()
        }),
    );
    assert!(!has(&shown, "SCHEMA_RATING_NOT_VISIBLE"));
}

#[test]
fn breadcrumb_trail_visible_in_layout_needs_breadcrumb_markup() {
    let html = r#"<nav class="breadcrumb"><a href="/">Home</a></nav><article>Post</article>"#;
    let visible = LayoutFacts {
        layout_mode: "legacy".into(),
        elements: vec![ElementFact {
            selector: "nav.breadcrumb".into(),
            tag: "nav".into(),
            classes: vec!["breadcrumb".into()],
            desktop: Some(Rect {
                x: 0,
                y: 0,
                w: 300,
                h: 20,
            }),
            ..Default::default()
        }],
        ..Default::default()
    };
    let found = findings(html, None, Some(visible));
    assert!(
        has(&found, "SCHEMA_BREADCRUMB_MISSING"),
        "{:?}",
        codes(&found)
    );

    let hidden = LayoutFacts {
        layout_mode: "legacy".into(),
        elements: vec![ElementFact {
            selector: "nav.breadcrumb".into(),
            tag: "nav".into(),
            classes: vec!["breadcrumb".into()],
            desktop: Some(Rect {
                x: 0,
                y: 0,
                w: 300,
                h: 20,
            }),
            ..Default::default()
        }],
        hidden_text: vec![HiddenTextFact {
            selector: "nav.breadcrumb".into(),
            reason: "display:none".into(),
            chars: 4,
            ..Default::default()
        }],
        ..Default::default()
    };
    assert!(!has(
        &findings(html, None, Some(hidden)),
        "SCHEMA_BREADCRUMB_MISSING"
    ));
}

#[test]
fn breadcrumb_with_an_empty_box_is_not_visible() {
    let html = r#"<nav class="breadcrumb"><a href="/">Home</a></nav>"#;
    let empty = LayoutFacts {
        layout_mode: "legacy".into(),
        elements: vec![ElementFact {
            selector: "nav.breadcrumb".into(),
            tag: "nav".into(),
            classes: vec!["breadcrumb".into()],
            desktop: Some(Rect::default()),
            ..Default::default()
        }],
        ..Default::default()
    };
    assert!(!has(
        &findings(html, None, Some(empty)),
        "SCHEMA_BREADCRUMB_MISSING"
    ));
}

#[test]
fn visible_text_keeps_rated_value_outside_scripts() {
    let html = "<h1>Widget</h1><div id=\"s\">Rated 4.8</div><script type=\"application/ld+json\">{\"ratingValue\":\"9.9\"}</script>";
    let vis = super::visible::Visible::new(
        &page(html),
        Some(&LayoutFacts {
            layout_mode: "legacy".into(),
            ..Default::default()
        }),
        None,
    );
    assert!(vis.shows("4.8"), "text was {:?}", vis.text_for_test());
    assert!(!vis.shows("9.9"));
}

#[test]
fn high_value_type_warns_only_when_types_exist_and_none_is_high_value() {
    let org = format!(
        "{{{CTX},\"@type\":\"Organization\",\"name\":\"Acme\",\"url\":\"https://e.test\"}}"
    );
    let found = findings(&jsonld(&org), None, None);
    assert!(has(&found, "SCHEMA_NO_HIGH_VALUE_TYPE"));
    let product = format!("{{{CTX},\"@type\":\"Product\",\"name\":\"W\"}}");
    assert!(!has(
        &findings(&jsonld(&product), None, None),
        "SCHEMA_NO_HIGH_VALUE_TYPE"
    ));
    assert!(!has(
        &findings("<p>x</p>", None, None),
        "SCHEMA_NO_HIGH_VALUE_TYPE"
    ));
}

#[test]
fn open_graph_type_missing_only_when_other_og_tags_exist() {
    let partial = r#"<meta property="og:title" content="T"><p>x</p>"#;
    assert!(has(
        &findings(partial, None, None),
        "SCHEMA_OG_TYPE_MISSING"
    ));
    let full =
        r#"<meta property="og:title" content="T"><meta property="og:type" content="website">"#;
    assert!(!has(&findings(full, None, None), "SCHEMA_OG_TYPE_MISSING"));
    assert!(!has(
        &findings("<p>x</p>", None, None),
        "SCHEMA_OG_TYPE_MISSING"
    ));
}

#[test]
fn twitter_image_missing_only_when_card_is_set() {
    let card_only = r#"<meta name="twitter:card" content="summary">"#;
    assert!(has(
        &findings(card_only, None, None),
        "SCHEMA_TWITTER_IMAGE_MISSING"
    ));
    let both = r#"<meta name="twitter:card" content="summary"><meta name="twitter:image" content="i.png">"#;
    assert!(!has(
        &findings(both, None, None),
        "SCHEMA_TWITTER_IMAGE_MISSING"
    ));
    assert!(!has(
        &findings("<p>x</p>", None, None),
        "SCHEMA_TWITTER_IMAGE_MISSING"
    ));
}

#[test]
fn date_markup_from_json_ld_time_element_or_meta() {
    let bare = "<p>x</p>";
    assert!(has(
        &findings(bare, None, None),
        "SCHEMA_DATE_MARKUP_MISSING"
    ));
    let meta = r#"<meta property="article:published_time" content="2026-05-01">"#;
    assert!(!has(
        &findings(meta, None, None),
        "SCHEMA_DATE_MARKUP_MISSING"
    ));
    let time = r#"<time datetime="2026-05-01">May 1</time>"#;
    assert!(!has(
        &findings(time, None, None),
        "SCHEMA_DATE_MARKUP_MISSING"
    ));
    let article = format!("{{{CTX},\"@type\":\"Article\",\"headline\":\"h\",\"author\":\"a\",\"datePublished\":\"2026-05-01\"}}");
    assert!(!has(
        &findings(&jsonld(&article), None, None),
        "SCHEMA_DATE_MARKUP_MISSING"
    ));
}

#[test]
fn faq_markup_is_a_site_check_for_two_questions() {
    use crate::seo_rules::schema::site_checks;
    let faq = |n: usize| {
        let qs: Vec<String> = (0..n)
            .map(|i| format!("{{\"@type\":\"Question\",\"name\":\"Q{i}\",\"acceptedAnswer\":{{\"@type\":\"Answer\",\"text\":\"A{i}\"}}}}"))
            .collect();
        format!(
            "{{{CTX},\"@type\":\"FAQPage\",\"mainEntity\":[{}]}}",
            qs.join(",")
        )
    };
    let run_site = |body: &str| {
        let mut inputs = SiteInputs::default();
        inputs.start_url = URL.to_string();
        inputs
            .pages
            .push(page(&format!("<html>{}</html>", jsonld(body))));
        site_checks(&inputs)
    };
    assert!(has(&run_site(&faq(1)), "SCHEMA_FAQ_MARKUP_ABSENT"));
    assert!(!has(&run_site(&faq(2)), "SCHEMA_FAQ_MARKUP_ABSENT"));
}
