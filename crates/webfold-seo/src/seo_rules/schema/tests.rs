//! Fixture tests for the schema rules. Each rule has a case that triggers it and a case that
//! does not. Page checks run on one page; site checks run on a crawl of several.

use super::{page_checks, site_checks, COVERAGE};
use crate::seo::{JsonLdBlock, SignalSeverity};
use crate::seo_audit::{CrawledPage, SiteInputs};
use std::collections::BTreeSet;

const HOME: &str = "https://example.test/";
const POST: &str = "https://example.test/blog/post-1";
const SHOP: &str = "https://example.test/products/item-1";
const ORG_ID: &str = "https://example.test/#org";

fn page(url: &str, html: &str, blocks: &[&str]) -> CrawledPage {
    let mut p = CrawledPage {
        url: url.to_string(),
        status: 200,
        html: html.to_string(),
        ..Default::default()
    };
    p.analysis.json_ld = blocks
        .iter()
        .map(|raw| JsonLdBlock {
            type_name: String::new(),
            raw: raw.to_string(),
        })
        .collect();
    p
}

/// Codes from the page checks of one page. Also checks that a Pass (an observation made with
/// `info`) is never penalised, so it cannot change a score.
fn run_page(p: &CrawledPage) -> Vec<&'static str> {
    let found = page_checks(&SiteInputs::default(), p, false);
    assert!(found
        .iter()
        .all(|f| f.severity != SignalSeverity::Pass || !f.penalized));
    found.iter().map(|f| f.code).collect()
}

fn run(url: &str, html: &str, blocks: &[&str]) -> Vec<&'static str> {
    run_page(&page(url, html, blocks))
}

/// Codes from the site checks of a crawl whose first page is the start URL.
fn run_site(pages: Vec<CrawledPage>) -> Vec<&'static str> {
    let start_url = pages.first().map(|p| p.url.clone()).unwrap_or_default();
    let inputs = SiteInputs {
        start_url,
        pages,
        ..Default::default()
    };
    let found = site_checks(&inputs);
    assert!(found.iter().all(|f| f.severity != SignalSeverity::Pass));
    found.iter().map(|f| f.code).collect()
}

fn has(codes: &[&str], code: &str) -> bool {
    codes.contains(&code)
}

const CTX: &str = r#""@context":"https://schema.org""#;

#[test]
fn coverage_pairs_are_well_formed() {
    let mut seen = BTreeSet::new();
    for (incumbent, code) in COVERAGE {
        // Core codes (emitted by seo.rs) may be claimed too; family codes start with SCHEMA_.
        assert!(
            code.starts_with("SCHEMA_") || crate::seo_rules::CORE_CODES.contains(code),
            "{code}"
        );
        assert!(
            [
                "seomator:",
                "squirrelscan:",
                "seosmith:",
                "rustyseo:",
                "ansvisor:",
                "lighthouse:"
            ]
            .iter()
            .any(|p| incumbent.starts_with(p)),
            "{incumbent}"
        );
        // Each (incumbent, code) pair appears once.
        assert!(
            seen.insert((*incumbent, *code)),
            "duplicate pair {incumbent} {code}"
        );
    }
}

#[test]
fn json_validity_and_structure() {
    assert!(has(&run(HOME, "", &["{not json"]), "SCHEMA_JSON_INVALID"));
    let ok = r#"{"@context":"https://schema.org","@type":"WebSite","@id":"https://example.test/#website","name":"x"}"#;
    assert!(!has(&run(HOME, "", &[ok]), "SCHEMA_JSON_INVALID"));
    assert!(has(
        &run(HOME, "", &["\"just text\""]),
        "SCHEMA_JSON_LD_STRUCTURE"
    ));
    assert!(has(
        &run(HOME, "", &[r#"{"@type":"WebSite","name":"x"}"#]),
        "SCHEMA_JSON_LD_STRUCTURE"
    ));
    assert!(!has(&run(HOME, "", &[ok]), "SCHEMA_JSON_LD_STRUCTURE"));
    let untyped = format!(r#"{{{CTX},"name":"x"}}"#);
    assert!(has(&run(HOME, "", &[&untyped]), "SCHEMA_TYPE_MISSING"));
    assert!(!has(&run(HOME, "", &[ok]), "SCHEMA_TYPE_MISSING"));
}

#[test]
fn structured_data_present_counts_microdata() {
    assert!(has(
        &run(POST, "<html><p>plain</p></html>", &[]),
        "SCHEMA_STRUCTURED_DATA_MISSING"
    ));
    assert!(!has(
        &run(POST, "<div itemscope itemtype=\"x\"></div>", &[]),
        "SCHEMA_STRUCTURED_DATA_MISSING"
    ));
    assert!(!has(
        &run(POST, "<script type='application/ld+json'>", &[]),
        "SCHEMA_STRUCTURED_DATA_MISSING"
    ));
}

#[test]
fn article_fields_and_dates() {
    let bare = format!(r#"{{{CTX},"@type":"Article","headline":"x"}}"#);
    let codes = run(POST, "", &[&bare]);
    assert!(has(&codes, "SCHEMA_ARTICLE_FIELD_MISSING"));
    assert!(!has(&codes, "SCHEMA_ARTICLE_DATE_NOT_ISO"));
    let full = format!(
        r#"{{{CTX},"@type":"BlogPosting","headline":"x","author":{{"@type":"Person","name":"Jo"}},"datePublished":"2026-03-01"}}"#
    );
    assert!(!has(
        &run(POST, "", &[&full]),
        "SCHEMA_ARTICLE_FIELD_MISSING"
    ));
    let dated = format!(
        r#"{{{CTX},"@type":"Article","headline":"x","author":"Jo","datePublished":"1 March 2026"}}"#
    );
    assert!(has(
        &run(POST, "", &[&dated]),
        "SCHEMA_ARTICLE_DATE_NOT_ISO"
    ));
}

#[test]
fn product_fields_and_rating() {
    let bare = format!(r#"{{{CTX},"@type":"Product","name":"Mug"}}"#);
    let codes = run(SHOP, "", &[&bare]);
    assert!(has(&codes, "SCHEMA_PRODUCT_FIELD_MISSING"));
    assert!(has(&codes, "SCHEMA_PRODUCT_RATING_MISSING"));
    let full = format!(
        r#"{{{CTX},"@type":"Product","name":"Mug","image":"m.jpg",
        "offers":{{"@type":"Offer","price":"9","priceCurrency":"AUD","availability":"InStock"}},
        "aggregateRating":{{"@type":"AggregateRating","ratingValue":"4","ratingCount":"2"}}}}"#
    );
    let codes = run(SHOP, "", &[&full]);
    assert!(!has(&codes, "SCHEMA_PRODUCT_FIELD_MISSING"));
    assert!(!has(&codes, "SCHEMA_PRODUCT_RATING_MISSING"));
}

#[test]
fn local_business_fields_and_location() {
    let thin = format!(
        r#"{{{CTX},"@type":"LocalBusiness","name":"Cafe","address":{{"@type":"PostalAddress","streetAddress":"1 St"}}}}"#
    );
    let codes = run(HOME, "", &[&thin]);
    assert!(has(&codes, "SCHEMA_LOCAL_BUSINESS_FIELD_MISSING"));
    assert!(!has(&codes, "SCHEMA_LOCAL_BUSINESS_LOCATION_MISSING"));
    let nowhere = format!(r#"{{{CTX},"@type":"Restaurant","name":"Cafe"}}"#);
    assert!(has(
        &run(HOME, "", &[&nowhere]),
        "SCHEMA_LOCAL_BUSINESS_LOCATION_MISSING"
    ));
    let whole = format!(
        r#"{{{CTX},"@type":"LocalBusiness","name":"Cafe","address":{{"@type":"PostalAddress","streetAddress":"1 St","addressLocality":"Perth","addressCountry":"AU"}}}}"#
    );
    let codes = run(HOME, "", &[&whole]);
    assert!(!has(&codes, "SCHEMA_LOCAL_BUSINESS_FIELD_MISSING"));
    assert!(!has(&codes, "SCHEMA_LOCAL_BUSINESS_LOCATION_MISSING"));
}

#[test]
fn faq_structure_and_answer_text() {
    let none = format!(r#"{{{CTX},"@type":"FAQPage"}}"#);
    assert!(has(&run(POST, "", &[&none]), "SCHEMA_FAQ_FIELD_MISSING"));
    let no_answer =
        format!(r#"{{{CTX},"@type":"FAQPage","mainEntity":[{{"@type":"Question","name":"q"}}]}}"#);
    assert!(has(
        &run(POST, "", &[&no_answer]),
        "SCHEMA_FAQ_FIELD_MISSING"
    ));
    let no_text = format!(
        r#"{{{CTX},"@type":"FAQPage","mainEntity":[{{"@type":"Question","name":"q","acceptedAnswer":{{"@type":"Answer"}}}}]}}"#
    );
    let codes = run(POST, "", &[&no_text]);
    assert!(has(&codes, "SCHEMA_FAQ_ANSWER_TEXT_MISSING"));
    assert!(!has(&codes, "SCHEMA_FAQ_FIELD_MISSING"));
    let good = format!(
        r#"{{{CTX},"@type":"FAQPage","mainEntity":[{{"@type":"Question","name":"q","acceptedAnswer":{{"@type":"Answer","text":"a"}}}}]}}"#
    );
    let codes = run(POST, "", &[&good]);
    assert!(
        !has(&codes, "SCHEMA_FAQ_ANSWER_TEXT_MISSING") && !has(&codes, "SCHEMA_FAQ_FIELD_MISSING")
    );
}

#[test]
fn breadcrumb_structure_and_visible_trail() {
    let unordered = format!(
        r#"{{{CTX},"@type":"BreadcrumbList","itemListElement":[{{"@type":"ListItem","position":2,"name":"a"}},{{"@type":"ListItem","position":1,"name":"b"}}]}}"#
    );
    assert!(has(
        &run(POST, "", &[&unordered]),
        "SCHEMA_BREADCRUMB_INVALID"
    ));
    let unnamed = format!(
        r#"{{{CTX},"@type":"BreadcrumbList","itemListElement":[{{"@type":"ListItem","position":1}}]}}"#
    );
    assert!(has(
        &run(POST, "", &[&unnamed]),
        "SCHEMA_BREADCRUMB_INVALID"
    ));
    let good = format!(
        r#"{{{CTX},"@type":"BreadcrumbList","itemListElement":[{{"@type":"ListItem","position":1,"name":"Home"}},{{"@type":"ListItem","position":2,"name":"Blog"}}]}}"#
    );
    let trail = "<nav class=\"breadcrumb\"><a>Home</a></nav>";
    assert!(!has(&run(POST, "", &[&good]), "SCHEMA_BREADCRUMB_INVALID"));
    assert!(has(&run(POST, trail, &[]), "SCHEMA_BREADCRUMB_MISSING"));
    assert!(!has(
        &run(POST, trail, &[&good]),
        "SCHEMA_BREADCRUMB_MISSING"
    ));
    assert!(!has(&run(HOME, trail, &[]), "SCHEMA_BREADCRUMB_MISSING"));
}

#[test]
fn website_search_on_the_homepage() {
    let plain =
        format!(r#"{{{CTX},"@type":"WebSite","@id":"https://example.test/#website","name":"x"}}"#);
    assert!(has(
        &run(HOME, "", &[&plain]),
        "SCHEMA_WEBSITE_SEARCH_MISSING"
    ));
    let half = format!(
        r#"{{{CTX},"@type":"WebSite","@id":"https://example.test/#website","potentialAction":{{"@type":"SearchAction","target":"https://example.test/?q={{q}}"}}}}"#
    );
    assert!(has(
        &run(HOME, "", &[&half]),
        "SCHEMA_WEBSITE_SEARCH_INCOMPLETE"
    ));
    let full = format!(
        r#"{{{CTX},"@type":"WebSite","@id":"https://example.test/#website","potentialAction":{{"@type":"SearchAction","target":"t","query-input":"required name=q"}}}}"#
    );
    let codes = run(HOME, "", &[&full]);
    assert!(
        !has(&codes, "SCHEMA_WEBSITE_SEARCH_MISSING")
            && !has(&codes, "SCHEMA_WEBSITE_SEARCH_INCOMPLETE")
    );
    assert!(!has(
        &run(POST, "", &[&plain]),
        "SCHEMA_WEBSITE_SEARCH_MISSING"
    ));
}

#[test]
fn organization_fields_logo_and_social_profiles() {
    let bare = format!(r#"{{{CTX},"@type":"Organization","@id":"{ORG_ID}","name":"Acme"}}"#);
    let codes = run(HOME, "", &[&bare]);
    assert!(has(&codes, "SCHEMA_ORGANIZATION_FIELD_MISSING"));
    assert!(has(&codes, "SCHEMA_ORGANIZATION_LOGO_MISSING"));
    let full = format!(
        r#"{{{CTX},"@type":"Organization","@id":"{ORG_ID}","name":"Acme","url":"https://example.test","logo":"l.png","sameAs":["https://github.com/acme"]}}"#
    );
    let codes = run(HOME, "", &[&full]);
    assert!(
        !has(&codes, "SCHEMA_ORGANIZATION_FIELD_MISSING")
            && !has(&codes, "SCHEMA_ORGANIZATION_LOGO_MISSING")
    );
    let mut p = page(HOME, "", &[&full]);
    p.analysis.social_handles.twitter.push("acme".into());
    assert!(has(
        &run_page(&p),
        "SCHEMA_ORGANIZATION_SAMEAS_SOCIAL_MISSING"
    ));
}

#[test]
fn video_object_fields_and_duration() {
    let bare = format!(r#"{{{CTX},"@type":"VideoObject","name":"v"}}"#);
    let codes = run(POST, "", &[&bare]);
    assert!(
        has(&codes, "SCHEMA_VIDEO_FIELD_MISSING") && has(&codes, "SCHEMA_VIDEO_DURATION_INVALID")
    );
    let full = |d: &str| {
        format!(
            r#"{{{CTX},"@type":"VideoObject","name":"v","description":"d","thumbnailUrl":"t.jpg","uploadDate":"2026-01-02","contentUrl":"v.mp4","duration":"{d}"}}"#
        )
    };
    let codes = run(POST, "", &[&full("PT5M")]);
    assert!(
        !has(&codes, "SCHEMA_VIDEO_FIELD_MISSING") && !has(&codes, "SCHEMA_VIDEO_DURATION_INVALID")
    );
    assert!(has(
        &run(POST, "", &[&full("5 min")]),
        "SCHEMA_VIDEO_DURATION_INVALID"
    ));
}

#[test]
fn review_and_aggregate_rating_fields() {
    let review = format!(r#"{{{CTX},"@type":"Review","reviewBody":"ok"}}"#);
    assert!(has(
        &run(POST, "", &[&review]),
        "SCHEMA_REVIEW_FIELD_MISSING"
    ));
    let agg = format!(r#"{{{CTX},"@type":"AggregateRating","ratingCount":3}}"#);
    assert!(has(
        &run(POST, "", &[&agg]),
        "SCHEMA_AGGREGATE_RATING_MISSING"
    ));
    let good = format!(
        r#"{{{CTX},"@type":"Product","name":"m","review":{{"@type":"Review","author":"Jo","reviewRating":{{"@type":"Rating","ratingValue":"5"}}}},"aggregateRating":{{"@type":"AggregateRating","ratingValue":"5","ratingCount":3}}}}"#
    );
    let codes = run(POST, "", &[&good]);
    assert!(
        !has(&codes, "SCHEMA_REVIEW_FIELD_MISSING")
            && !has(&codes, "SCHEMA_AGGREGATE_RATING_MISSING")
    );
}

#[test]
fn required_fields_for_other_rich_result_types() {
    let event = format!(r#"{{{CTX},"@type":"Event","name":"Fair","startDate":"2026-05-01"}}"#);
    assert!(has(
        &run(POST, "", &[&event]),
        "SCHEMA_REQUIRED_FIELD_MISSING"
    ));
    let full = format!(
        r#"{{{CTX},"@type":"Event","name":"Fair","startDate":"2026-05-01","location":{{"@type":"Place","name":"Hall"}}}}"#
    );
    assert!(!has(
        &run(POST, "", &[&full]),
        "SCHEMA_REQUIRED_FIELD_MISSING"
    ));
}

#[test]
fn rating_scope_and_visibility() {
    let rating =
        format!(r#"{{{CTX},"@type":"AggregateRating","ratingValue":4.8,"ratingCount":10}}"#);
    let shown = run(HOME, "<p>Rated 4.8 stars</p>", &[&rating]);
    assert!(!has(&shown, "SCHEMA_RATING_NOT_VISIBLE") && !has(&shown, "SCHEMA_RATING_OFF_TOPIC"));
    let hidden = run("https://example.test/privacy", "<p>Policy</p>", &[&rating]);
    assert!(has(&hidden, "SCHEMA_RATING_OFF_TOPIC") && has(&hidden, "SCHEMA_RATING_NOT_VISIBLE"));
    let script_only = "<script>var x = 4.8;</script><p>none</p>";
    assert!(has(
        &run(HOME, script_only, &[&rating]),
        "SCHEMA_RATING_NOT_VISIBLE"
    ));
}

/// The source suite's `schema_lint.py` rating rule: `ratingValue` must sit inside
/// `worstRating..bestRating`, which Google reads as 1..5 when neither bound is written.
#[test]
fn rating_range_follows_the_written_bounds() {
    let aggregate = |value: &str, extra: &str| {
        format!(
            r#"{{{CTX},"@type":"Product","name":"m","aggregateRating":{{"@type":"AggregateRating","ratingValue":"{value}","ratingCount":3{extra}}}}}"#
        )
    };
    // 9.9 of 5, and 0 of 1, with the bounds not written
    for value in ["9.9", "0"] {
        let codes = run(
            SHOP,
            &format!("<p>Rated {value}</p>"),
            &[&aggregate(value, "")],
        );
        assert!(has(&codes, "SCHEMA_RATING_OUT_OF_RANGE"), "{value}");
    }
    // inside the default scale
    assert!(!has(
        &run(SHOP, "<p>Rated 4.8</p>", &[&aggregate("4.8", "")]),
        "SCHEMA_RATING_OUT_OF_RANGE"
    ));
    // the bounds written decide: 7 is inside 1..10, and 0 inside 0..5
    assert!(!has(
        &run(
            SHOP,
            "<p>Rated 7</p>",
            &[&aggregate("7", r#","bestRating":10"#)]
        ),
        "SCHEMA_RATING_OUT_OF_RANGE"
    ));
    assert!(!has(
        &run(
            SHOP,
            "<p>Rated 0</p>",
            &[&aggregate("0", r#","worstRating":0"#)]
        ),
        "SCHEMA_RATING_OUT_OF_RANGE"
    ));
    // a Review's nested reviewRating is judged too, and a number may be a JSON number
    let review = |value: &str| {
        format!(
            r#"{{{CTX},"@type":"Review","itemReviewed":{{"@type":"Product","name":"m"}},"author":{{"@type":"Person","name":"A"}},"reviewRating":{{"@type":"Rating","ratingValue":{value}}}}}"#
        )
    };
    assert!(!has(
        &run(SHOP, "<p>Rated 5</p>", &[&review("5")]),
        "SCHEMA_RATING_OUT_OF_RANGE"
    ));
    assert!(has(
        &run(SHOP, "<p>Rated 6</p>", &[&review("6")]),
        "SCHEMA_RATING_OUT_OF_RANGE"
    ));
    // a ratingValue that is not a number is not a range finding
    assert!(!has(
        &run(SHOP, "<p>Rated great</p>", &[&aggregate("great", "")]),
        "SCHEMA_RATING_OUT_OF_RANGE"
    ));
}

/// The source suite's placeholder blacklist: template text left in the structured data.
#[test]
fn placeholder_text_in_structured_data_is_reported() {
    let clean = format!(
        r#"{{{CTX},"@type":"Organization","name":"Harbor Garden","address":{{"@type":"PostalAddress","addressLocality":"Hobart"}}}}"#
    );
    assert!(!has(&run(HOME, "", &[&clean]), "SCHEMA_PLACEHOLDER_VALUE"));
    let templated = format!(
        r#"{{{CTX},"@type":"Organization","name":"[Business Name]","address":{{"@type":"PostalAddress","addressLocality":"[City]"}},"description":"TODO: describe the business","logo":"https://example.com/logo.png"}}"#
    );
    let found = super::page_checks(
        &SiteInputs::default(),
        &page(HOME, "", &[&templated]),
        false,
    )
    .into_iter()
    .find(|f| f.code == "SCHEMA_PLACEHOLDER_VALUE")
    .expect("placeholder finding");
    for token in ["[Business Name]", "[City]", "TODO", "example.com"] {
        assert!(found.message.contains(token), "{}", found.message);
    }
    // a word that merely contains TODO is not a leftover, and a page served on an example
    // domain is not judged for naming its own host
    let fine = format!(
        r#"{{{CTX},"@type":"Organization","name":"TODOS Ltd","url":"https://{}/"}}"#,
        "example.com"
    );
    assert!(!has(
        &run("https://www.example.com/", "", &[&fine]),
        "SCHEMA_PLACEHOLDER_VALUE"
    ));
    // but another page naming the reserved domain is
    assert!(has(
        &run(
            HOME,
            "",
            &[&format!(
                r#"{{{CTX},"@type":"Organization","name":"Harbor Garden","url":"https://example.org/"}}"#
            )]
        ),
        "SCHEMA_PLACEHOLDER_VALUE"
    ));
    // markup in the HTML itself is read the same way
    let inline = format!(
        r#"<script type="application/ld+json">{{{CTX},"@type":"Organization","name":"[INSERT NAME]"}}</script>"#
    );
    assert!(has(&run(HOME, &inline, &[]), "SCHEMA_PLACEHOLDER_VALUE"));
}

#[test]
fn expected_type_from_og_type() {
    let mut p = page(POST, "", &[]);
    p.analysis
        .og
        .insert("type".to_string(), "article".to_string());
    assert!(has(&run_page(&p), "SCHEMA_EXPECTED_TYPE_MISSING"));
    let article = format!(r#"{{{CTX},"@type":"Article","headline":"x"}}"#);
    let mut p = page(POST, "", &[&article]);
    p.analysis
        .og
        .insert("type".to_string(), "article".to_string());
    assert!(!has(&run_page(&p), "SCHEMA_EXPECTED_TYPE_MISSING"));
}

#[test]
fn article_author_must_be_an_entity() {
    let bare = format!(r#"{{{CTX},"@type":"Article","headline":"x","author":"Jo"}}"#);
    assert!(has(&run(POST, "", &[&bare]), "SCHEMA_AUTHOR_NOT_ENTITY"));
    let entity = format!(
        r#"{{{CTX},"@type":"Article","headline":"x","author":{{"@type":"Person","@id":"https://example.test/#jo","name":"Jo"}}}}"#
    );
    assert!(!has(&run(POST, "", &[&entity]), "SCHEMA_AUTHOR_NOT_ENTITY"));
}

#[test]
fn typed_person_author_is_an_entity_even_without_an_id() {
    // A typed Person is itself an entity; only an untyped name is not.
    let typed = format!(
        r#"{{{CTX},"@type":"Article","headline":"x","author":{{"@type":"Person","name":"Jo"}}}}"#
    );
    assert!(!has(&run(POST, "", &[&typed]), "SCHEMA_AUTHOR_NOT_ENTITY"));
    let untyped = format!(r#"{{{CTX},"@type":"Article","headline":"x","author":{{"name":"Jo"}}}}"#);
    assert!(has(&run(POST, "", &[&untyped]), "SCHEMA_AUTHOR_NOT_ENTITY"));
}

#[test]
fn embedded_publisher_without_an_id_is_not_a_graph_node() {
    // The publisher is a helper object inside the Article, not an entity the graph must reference.
    let embedded = format!(
        r#"{{{CTX},"@type":"Article","headline":"x","publisher":{{"@type":"Organization","name":"Acme"}}}}"#
    );
    assert!(!has(
        &run(POST, "", &[&embedded]),
        "SCHEMA_ENTITY_ID_MISSING"
    ));
}

#[test]
fn entity_ids_on_the_page() {
    let no_id = format!(r#"{{{CTX},"@type":"Organization","name":"Acme"}}"#);
    assert!(has(&run(HOME, "", &[&no_id]), "SCHEMA_ENTITY_ID_MISSING"));
    let relative = format!(r##"{{{CTX},"@type":"Organization","@id":"#org","name":"Acme"}}"##);
    assert!(has(
        &run(HOME, "", &[&relative]),
        "SCHEMA_ENTITY_ID_RELATIVE"
    ));
    let absolute = format!(r#"{{{CTX},"@type":"Organization","@id":"{ORG_ID}","name":"Acme"}}"#);
    let codes = run(HOME, "", &[&absolute]);
    assert!(!has(&codes, "SCHEMA_ENTITY_ID_MISSING") && !has(&codes, "SCHEMA_ENTITY_ID_RELATIVE"));
}

#[test]
fn video_elements_in_the_html() {
    let bare = "<video src=\"a.mp4\"></video>";
    let codes = run(POST, bare, &[]);
    assert!(has(&codes, "SCHEMA_VIDEO_POSTER_MISSING"));
    assert!(has(&codes, "SCHEMA_VIDEO_CAPTIONS_MISSING"));
    assert!(has(&codes, "SCHEMA_VIDEO_MARKUP_MISSING"));
    let ready = "<video poster=\"p.jpg\"><track kind=\"subtitles\" src=\"c.vtt\"></video>";
    let object = format!(r#"{{{CTX},"@type":"VideoObject","name":"v"}}"#);
    let codes = run(POST, ready, &[&object]);
    assert!(
        !has(&codes, "SCHEMA_VIDEO_POSTER_MISSING")
            && !has(&codes, "SCHEMA_VIDEO_CAPTIONS_MISSING")
    );
    assert!(!has(&codes, "SCHEMA_VIDEO_MARKUP_MISSING"));
    let embed = "<iframe src=\"https://www.youtube.com/embed/abc\"></iframe>";
    assert!(has(&run(POST, embed, &[]), "SCHEMA_VIDEO_MARKUP_MISSING"));
}

#[test]
fn no_video_markup_without_a_video() {
    assert!(!has(
        &run(POST, "<p>no media</p>", &[]),
        "SCHEMA_VIDEO_MARKUP_MISSING"
    ));
}

fn product_page(url: &str, with_product: bool) -> CrawledPage {
    let product = format!(
        r#"{{{CTX},"@type":"Product","name":"p{url}","image":"i.jpg","offers":{{"price":"1","priceCurrency":"AUD","availability":"InStock"}}}}"#
    );
    if with_product {
        page(url, "", &[&product])
    } else {
        page(url, "", &[])
    }
}

#[test]
fn site_entity_conflicts_and_drift() {
    let logo = |l: &str| {
        format!(r#"{{{CTX},"@type":"Organization","@id":"{ORG_ID}","name":"Acme","logo":"{l}"}}"#)
    };
    let a = page(HOME, "", &[&logo("a.png")]);
    let b = page(POST, "", &[&logo("b.png")]);
    assert!(has(&run_site(vec![a, b]), "SCHEMA_ENTITY_CONFLICT"));
    let same_a = page(HOME, "", &[&logo("a.png")]);
    let same_b = page(POST, "", &[&logo("a.png")]);
    assert!(!has(
        &run_site(vec![same_a, same_b]),
        "SCHEMA_ENTITY_CONFLICT"
    ));

    let renamed_a = page(
        HOME,
        "",
        &[&format!(
            r#"{{{CTX},"@type":"Organization","@id":"{ORG_ID}","name":"Acme"}}"#
        )],
    );
    let renamed_b = page(
        POST,
        "",
        &[&format!(
            r#"{{{CTX},"@type":"Organization","@id":"{ORG_ID}","name":"Acme Ltd"}}"#
        )],
    );
    assert!(has(
        &run_site(vec![renamed_a, renamed_b]),
        "SCHEMA_ENTITY_NAME_CONFLICT"
    ));

    let org = page(
        HOME,
        "",
        &[&format!(
            r#"{{{CTX},"@type":"Organization","@id":"{ORG_ID}","name":"Acme"}}"#
        )],
    );
    let local = page(
        POST,
        "",
        &[&format!(
            r#"{{{CTX},"@type":"LocalBusiness","@id":"{ORG_ID}","name":"Acme"}}"#
        )],
    );
    let codes = run_site(vec![org, local]);
    assert!(has(&codes, "SCHEMA_ENTITY_FAMILY_DRIFT"));
    assert!(!has(&codes, "SCHEMA_ENTITY_TYPE_DRIFT"));
    // The same family with a different @type set is type drift, not family drift.
    let corp = page(
        HOME,
        "",
        &[&format!(
            r#"{{{CTX},"@type":"Organization","@id":"{ORG_ID}","name":"Acme"}}"#
        )],
    );
    let ltd = page(
        POST,
        "",
        &[&format!(
            r#"{{{CTX},"@type":"Corporation","@id":"{ORG_ID}","name":"Acme"}}"#
        )],
    );
    let codes = run_site(vec![corp, ltd]);
    assert!(has(&codes, "SCHEMA_ENTITY_TYPE_DRIFT"));
    assert!(!has(&codes, "SCHEMA_ENTITY_FAMILY_DRIFT"));
}

#[test]
fn site_references_and_publishers() {
    let article = |publisher: &str| {
        format!(r#"{{{CTX},"@type":"Article","headline":"x","publisher":{publisher}}}"#)
    };
    let pub_ref = article(&format!(r#"{{"@id":"{ORG_ID}"}}"#));
    let lone = page(POST, "", &[&pub_ref]);
    let home_site = page(
        HOME,
        "",
        &[&format!(
            r#"{{{CTX},"@type":"WebSite","@id":"https://example.test/#website","name":"x"}}"#
        )],
    );
    assert!(has(
        &run_site(vec![home_site, lone]),
        "SCHEMA_ENTITY_DANGLING"
    ));

    let declared = page(
        HOME,
        "",
        &[&format!(
            r#"{{{CTX},"@type":"Organization","@id":"{ORG_ID}","name":"Acme","url":"u","logo":"l"}}"#
        )],
    );
    let cited = page(POST, "", &[&pub_ref]);
    assert!(!has(
        &run_site(vec![declared, cited]),
        "SCHEMA_ENTITY_DANGLING"
    ));

    let undeclared = format!(
        r#"{{{CTX},"@type":"Article","headline":"x","mainEntity":{{"@id":"https://example.test/#thing"}}}}"#
    );
    let p = page(POST, "", &[&undeclared]);
    let h = page(
        HOME,
        "",
        &[&format!(
            r#"{{{CTX},"@type":"WebSite","@id":"https://example.test/#website","name":"x"}}"#
        )],
    );
    assert!(has(&run_site(vec![h, p]), "SCHEMA_ENTITY_REF_UNDECLARED"));

    let pa = page(
        POST,
        "",
        &[&article(r#"{"@type":"Organization","name":"Acme"}"#)],
    );
    let pb = page(
        SHOP,
        "",
        &[&article(r#"{"@type":"Organization","name":"Other Co"}"#)],
    );
    assert!(has(&run_site(vec![pa, pb]), "SCHEMA_PUBLISHER_MISMATCH"));
}

#[test]
fn site_splits_and_identity() {
    let org_a = format!(
        r#"{{{CTX},"@type":"Organization","@id":"https://example.test/#org","name":"Acme"}}"#
    );
    let org_b = format!(
        r#"{{{CTX},"@type":"Organization","@id":"https://other.test/#org","name":"ACME"}}"#
    );
    let codes = run_site(vec![page(HOME, "", &[&org_a]), page(POST, "", &[&org_b])]);
    assert!(has(&codes, "SCHEMA_ENTITY_SPLIT"));
    let per_a =
        format!(r#"{{{CTX},"@type":"Person","@id":"https://example.test/#p1","name":"Jo"}}"#);
    let per_b =
        format!(r#"{{{CTX},"@type":"Person","@id":"https://example.test/#p2","name":"Jo"}}"#);
    assert!(has(
        &run_site(vec![page(HOME, "", &[&per_a]), page(POST, "", &[&per_b])]),
        "SCHEMA_PERSON_SPLIT"
    ));

    let unnamed = format!(r#"{{{CTX},"@type":"Organization","name":"Acme"}}"#);
    let codes = run_site(vec![
        page(HOME, "", &[&unnamed]),
        page(POST, "", &[&unnamed]),
    ]);
    assert!(has(&codes, "SCHEMA_ENTITY_UNIDENTIFIED"));

    let article = format!(r#"{{{CTX},"@type":"Article","headline":"x","author":"Jo"}}"#);
    assert!(has(
        &run_site(vec![page(POST, "", &[&article])]),
        "SCHEMA_WEBSITE_MISSING"
    ));
}

#[test]
fn site_orphans_need_several_pages() {
    let person =
        format!(r#"{{{CTX},"@type":"Person","@id":"https://example.test/#solo","name":"Jo"}}"#);
    let one = run_site(vec![page(HOME, "", &[&person])]);
    assert!(!has(&one, "SCHEMA_ENTITY_ORPHAN"));
    let other =
        format!(r#"{{{CTX},"@type":"WebSite","@id":"https://example.test/#website","name":"x"}}"#);
    let codes = run_site(vec![page(HOME, "", &[&other]), page(POST, "", &[&person])]);
    assert!(has(&codes, "SCHEMA_ENTITY_ORPHAN"));
    let refer = format!(
        r#"{{{CTX},"@type":"Article","headline":"x","author":{{"@id":"https://example.test/#solo"}},"isPartOf":{{"@id":"https://example.test/#website"}}}}"#
    );
    let codes = run_site(vec![
        page(HOME, "", &[&other]),
        page(POST, "", &[&person]),
        page(SHOP, "", &[&refer]),
    ]);
    assert!(!has(&codes, "SCHEMA_ENTITY_ORPHAN"));
}

#[test]
fn site_organization_and_business_coverage() {
    let about = page("https://example.test/about", "", &[]);
    let home = page(HOME, "", &[]);
    assert!(has(
        &run_site(vec![home, about]),
        "SCHEMA_ORGANIZATION_MISSING"
    ));

    let org = format!(
        r#"{{{CTX},"@type":"Organization","@id":"{ORG_ID}","name":"Acme","url":"u","logo":"l"}}"#
    );
    assert!(has(
        &run_site(vec![page(HOME, "", &[&org])]),
        "SCHEMA_ORGANIZATION_SAMEAS_MISSING"
    ));

    let local = format!(r#"{{{CTX},"@type":"LocalBusiness","name":"Cafe","address":"1 St"}}"#);
    let repeated: Vec<CrawledPage> = (0..4)
        .map(|i| page(&format!("https://example.test/p{i}"), "", &[&local]))
        .collect();
    assert!(has(&run_site(repeated), "SCHEMA_LOCAL_BUSINESS_REPEATED"));
}

#[test]
fn site_sitewide_rating_and_coverage_outliers() {
    let rating =
        format!(r#"{{{CTX},"@type":"AggregateRating","ratingValue":"5","ratingCount":"9"}}"#);
    let sitewide: Vec<CrawledPage> = (0..4)
        .map(|i| page(&format!("https://example.test/x{i}"), "", &[&rating]))
        .collect();
    assert!(has(&run_site(sitewide), "SCHEMA_RATING_SITEWIDE"));

    let mut pages: Vec<CrawledPage> = (0..3)
        .map(|i| product_page(&format!("https://example.test/products/{i}"), true))
        .collect();
    let bare = product_page("https://example.test/products/9", false);
    let bare_url = bare.url.clone();
    pages.push(bare);
    let inputs = SiteInputs {
        start_url: HOME.to_string(),
        pages: pages.clone(),
        ..Default::default()
    };
    let outliers: Vec<&str> = site_checks(&inputs)
        .iter()
        .filter(|f| f.code == "SCHEMA_COVERAGE_OUTLIER")
        .filter_map(|f| f.url.as_deref())
        .collect::<Vec<_>>()
        .into_iter()
        .map(|u| if u == bare_url { "lacking" } else { "other" })
        .collect();
    assert_eq!(outliers, vec!["lacking"]);
    assert!(!has(
        &run_site(pages[..3].to_vec()),
        "SCHEMA_COVERAGE_OUTLIER"
    ));
}

#[test]
fn malformed_markup_never_panics() {
    let deep = "[".repeat(200) + &"]".repeat(200);
    let weird = [
        deep.as_str(),
        r#"{"@context":"https://schema.org","@graph":"x","@type":5,"@id":7}"#,
        r#"{"@context":"https://schema.org","@type":"Product","offers":"x","image":[]}"#,
        r#"{"@context":"https://schema.org","@type":["LocalBusiness"],"address":5,"name":null}"#,
        r#"{"@context":"https://schema.org","@type":"WebSite","potentialAction":[1,{"@type":"SearchAction"}]}"#,
        r#"{"@context":"https://schema.org","@type":"VideoObject","duration":"P","uploadDate":"2026-13-45T"}"#,
        r#"{"@context":"https://schema.org","@type":"Article","datePublished":"2026-03-01T1","author":[]}"#,
        r#"{"@context":"https://schema.org","@type":"BreadcrumbList","itemListElement":[5,{"position":"x"}]}"#,
    ];
    let html = "é<video\u{e9}<track kind=\"captions\"<video poster=\"x\" <breadcrumb <iframe src=\"https://youtube.com/embed/x\" <script>unterminated <style";
    for block in weird {
        run(HOME, html, &[block]);
        run(POST, html, &[block]);
    }
    run(HOME, html, &[]);
    run(POST, "<video", &[]);
    run("not a url", "", &[]);
    let pages: Vec<CrawledPage> = weird
        .iter()
        .enumerate()
        .map(|(i, b)| page(&format!("https://example.test/{i}"), html, &[b]))
        .collect();
    run_site(pages);
}

#[test]
fn nested_publisher_stub_is_not_a_missing_organization() {
    let article = r#"{"@context":"https://schema.org","@type":"Article","headline":"x","author":{"@type":"Person","name":"Jo","url":"https://example.test/about"},"datePublished":"2026-03-01","publisher":{"@type":"Organization","name":"Acme","logo":"l.png"}}"#;
    assert!(!has(
        &run(POST, "", &[article]),
        "SCHEMA_ORGANIZATION_FIELD_MISSING"
    ));
    let top =
        r#"{"@context":"https://schema.org","@type":"Organization","name":"Acme","logo":"l.png"}"#;
    assert!(has(
        &run(HOME, "", &[top]),
        "SCHEMA_ORGANIZATION_FIELD_MISSING"
    ));
}

#[test]
fn healthy_multi_page_site_raises_no_site_findings() {
    let home = page(
        HOME,
        "",
        &[r#"{"@context":"https://schema.org","@graph":[
        {"@type":"WebSite","@id":"https://example.test/#website","name":"Example","url":"https://example.test/",
         "potentialAction":{"@type":"SearchAction","target":"https://example.test/?q={q}","query-input":"required name=q"}},
        {"@type":"Organization","@id":"https://example.test/#org","name":"Acme","url":"https://example.test/",
         "logo":"https://example.test/logo.png","sameAs":["https://github.com/acme","https://www.linkedin.com/company/acme"]}]}"#],
    );
    let index = page(
        "https://example.test/blog/",
        "",
        &[r#"{"@context":"https://schema.org","@type":"CollectionPage","name":"Blog"}"#],
    );
    let post = |n: u32| {
        let raw = format!(
            r#"{{"@context":"https://schema.org","@type":"BlogPosting","headline":"Post {n}","datePublished":"2026-03-0{n}","author":{{"@type":"Person","name":"Jo","url":"https://example.test/about"}},"publisher":{{"@id":"https://example.test/#org"}},"isPartOf":{{"@id":"https://example.test/#website"}}}}"#
        );
        page(&format!("https://example.test/blog/post-{n}"), "", &[&raw])
    };
    let mut pages = vec![home, index];
    pages.extend((1..=4).map(post));
    let site_codes = run_site(pages.clone());
    for code in [
        "SCHEMA_ENTITY_CONFLICT",
        "SCHEMA_ENTITY_NAME_CONFLICT",
        "SCHEMA_ENTITY_FAMILY_DRIFT",
        "SCHEMA_ENTITY_TYPE_DRIFT",
        "SCHEMA_ENTITY_SPLIT",
        "SCHEMA_PERSON_SPLIT",
        "SCHEMA_ENTITY_REF_UNDECLARED",
        "SCHEMA_ENTITY_DANGLING",
        "SCHEMA_ENTITY_UNIDENTIFIED",
        "SCHEMA_PUBLISHER_MISMATCH",
        "SCHEMA_WEBSITE_MISSING",
        "SCHEMA_ORGANIZATION_MISSING",
        "SCHEMA_ORGANIZATION_SAMEAS_MISSING",
        "SCHEMA_LOCAL_BUSINESS_REPEATED",
        "SCHEMA_RATING_SITEWIDE",
        "SCHEMA_COVERAGE_OUTLIER",
        "SCHEMA_ENTITY_ORPHAN",
    ] {
        assert!(!has(&site_codes, code), "{code} fired on a healthy site");
    }
    for p in &pages {
        let codes = run_page(p);
        for code in [
            "SCHEMA_JSON_INVALID",
            "SCHEMA_TYPE_MISSING",
            "SCHEMA_STRUCTURED_DATA_MISSING",
        ] {
            assert!(!has(&codes, code), "{code} fired on {}", p.url);
        }
    }
}

#[test]
fn severities_follow_the_incumbents() {
    let org = format!(r#"{{{CTX},"@type":"Organization","name":"Acme","url":"u","logo":"l"}}"#);
    let unidentified = SiteInputs {
        start_url: HOME.to_string(),
        pages: vec![page(HOME, "", &[&org]), page(POST, "", &[&org])],
        ..Default::default()
    };
    let found = site_checks(&unidentified);
    let sev = found
        .iter()
        .find(|f| f.code == "SCHEMA_ENTITY_UNIDENTIFIED");
    assert_eq!(sev.map(|f| f.severity), Some(SignalSeverity::Fail));
    assert_eq!(sev.map(|f| f.penalized), Some(true));
    let no_website = SiteInputs {
        start_url: HOME.to_string(),
        pages: vec![page(
            POST,
            "",
            &[&format!(r#"{{{CTX},"@type":"Article","headline":"x"}}"#)],
        )],
        ..Default::default()
    };
    let found = site_checks(&no_website);
    let sev = found.iter().find(|f| f.code == "SCHEMA_WEBSITE_MISSING");
    assert_eq!(sev.map(|f| f.severity), Some(SignalSeverity::Warn));
    assert_eq!(sev.map(|f| f.penalized), Some(false));
}
