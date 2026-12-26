//! schema rules. Owned by one author at a time; see `seo_rules/mod.rs` for the contract.
//!
//! Page checks parse one page's JSON-LD (`graph`) and read its HTML (`html`); the per-type field
//! rules live in `types`. Site checks (`entity`) compare entities across every 2xx page.
//! Every finding code is unique across the table below, so each incumbent maps to one check.

mod entity;
mod graph;
mod html;
mod hygiene;
mod jsonld;
mod micro;
mod rdfa;
mod scan;
mod source;
mod types;
mod visible;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_sources;

use crate::seo::SignalSeverity;
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};
use crate::seo_probe::layoutfacts::LayoutFacts;
use crate::seo_rules::page_index;
use crate::seo_rules::{finding, is_ok};
use graph::Doc;
use visible::Visible;

const CATEGORY: &str = "structured_data";

/// Pairs of (incumbent rule id, our finding code) this family covers.
pub const COVERAGE: &[(&str, &str)] = &[
    ("seomator:schema-present", "SCHEMA_STRUCTURED_DATA_MISSING"),
    ("seomator:schema-valid", "SCHEMA_JSON_INVALID"),
    (
        "squirrelscan:structured-data/json-ld-valid",
        "SCHEMA_JSON_LD_STRUCTURE",
    ),
    ("seomator:schema-type", "SCHEMA_TYPE_MISSING"),
    (
        "seomator:schema-required-fields",
        "SCHEMA_REQUIRED_FIELD_MISSING",
    ),
    ("seomator:schema-article", "SCHEMA_ARTICLE_FIELD_MISSING"),
    (
        "squirrelscan:structured-data/article",
        "SCHEMA_ARTICLE_DATE_NOT_ISO",
    ),
    ("seomator:schema-product", "SCHEMA_PRODUCT_FIELD_MISSING"),
    (
        "squirrelscan:structured-data/product",
        "SCHEMA_PRODUCT_RATING_MISSING",
    ),
    (
        "seomator:schema-local-business",
        "SCHEMA_LOCAL_BUSINESS_FIELD_MISSING",
    ),
    (
        "squirrelscan:structured-data/local-business",
        "SCHEMA_LOCAL_BUSINESS_LOCATION_MISSING",
    ),
    ("seomator:schema-faq", "SCHEMA_FAQ_ANSWER_TEXT_MISSING"),
    (
        "squirrelscan:structured-data/faq",
        "SCHEMA_FAQ_FIELD_MISSING",
    ),
    ("seomator:schema-breadcrumb", "SCHEMA_BREADCRUMB_MISSING"),
    (
        "squirrelscan:structured-data/breadcrumb",
        "SCHEMA_BREADCRUMB_INVALID",
    ),
    (
        "seomator:schema-website-search",
        "SCHEMA_WEBSITE_SEARCH_MISSING",
    ),
    (
        "squirrelscan:structured-data/website-search",
        "SCHEMA_WEBSITE_SEARCH_INCOMPLETE",
    ),
    (
        "seomator:schema-organization",
        "SCHEMA_ORGANIZATION_FIELD_MISSING",
    ),
    (
        "squirrelscan:structured-data/organization",
        "SCHEMA_ORGANIZATION_LOGO_MISSING",
    ),
    (
        "squirrelscan:structured-data/organization",
        "SCHEMA_ORGANIZATION_SAMEAS_SOCIAL_MISSING",
    ),
    ("seomator:schema-video", "SCHEMA_VIDEO_FIELD_MISSING"),
    (
        "squirrelscan:structured-data/video",
        "SCHEMA_VIDEO_DURATION_INVALID",
    ),
    (
        "squirrelscan:video/video-schema",
        "SCHEMA_VIDEO_MARKUP_MISSING",
    ),
    (
        "squirrelscan:video/video-thumbnail",
        "SCHEMA_VIDEO_POSTER_MISSING",
    ),
    (
        "squirrelscan:video/video-accessible",
        "SCHEMA_VIDEO_CAPTIONS_MISSING",
    ),
    ("seomator:schema-review", "SCHEMA_REVIEW_FIELD_MISSING"),
    (
        "squirrelscan:structured-data/review",
        "SCHEMA_AGGREGATE_RATING_MISSING",
    ),
    ("seomator:schema-rating-scope", "SCHEMA_RATING_OFF_TOPIC"),
    ("seomator:schema-rating-scope", "SCHEMA_RATING_NOT_VISIBLE"),
    (
        "squirrelscan:structured-data/rating-scope",
        "SCHEMA_RATING_SITEWIDE",
    ),
    (
        "squirrelscan:structured-data/expected-type",
        "SCHEMA_EXPECTED_TYPE_MISSING",
    ),
    (
        "squirrelscan:structured-data/coverage-outlier",
        "SCHEMA_COVERAGE_OUTLIER",
    ),
    ("seomator:schema-entity-id", "SCHEMA_ENTITY_ID_MISSING"),
    (
        "squirrelscan:structured-data/entity-id-format",
        "SCHEMA_ENTITY_ID_RELATIVE",
    ),
    (
        "squirrelscan:structured-data/entity-identity",
        "SCHEMA_ENTITY_UNIDENTIFIED",
    ),
    ("seomator:schema-entity-conflict", "SCHEMA_ENTITY_CONFLICT"),
    (
        "squirrelscan:structured-data/entity-conflicts",
        "SCHEMA_ENTITY_NAME_CONFLICT",
    ),
    ("seomator:schema-entity-dangling", "SCHEMA_ENTITY_DANGLING"),
    (
        "squirrelscan:structured-data/entity-dangling",
        "SCHEMA_ENTITY_REF_UNDECLARED",
    ),
    (
        "seomator:schema-entity-type-drift",
        "SCHEMA_ENTITY_TYPE_DRIFT",
    ),
    (
        "squirrelscan:structured-data/entity-type-drift",
        "SCHEMA_ENTITY_FAMILY_DRIFT",
    ),
    ("seomator:schema-entity-split", "SCHEMA_ENTITY_SPLIT"),
    (
        "squirrelscan:structured-data/entity-split-identity",
        "SCHEMA_PERSON_SPLIT",
    ),
    (
        "squirrelscan:structured-data/entity-authors",
        "SCHEMA_AUTHOR_NOT_ENTITY",
    ),
    (
        "squirrelscan:structured-data/entity-publisher-mismatch",
        "SCHEMA_PUBLISHER_MISMATCH",
    ),
    (
        "squirrelscan:structured-data/entity-local-business-per-page",
        "SCHEMA_LOCAL_BUSINESS_REPEATED",
    ),
    (
        "squirrelscan:structured-data/entity-website-missing",
        "SCHEMA_WEBSITE_MISSING",
    ),
    (
        "squirrelscan:structured-data/entity-organization-missing",
        "SCHEMA_ORGANIZATION_MISSING",
    ),
    (
        "squirrelscan:structured-data/entity-sameas-missing",
        "SCHEMA_ORGANIZATION_SAMEAS_MISSING",
    ),
    (
        "squirrelscan:structured-data/entity-orphan",
        "SCHEMA_ENTITY_ORPHAN",
    ),
    ("seosmith:invalid_json_ld", "SCHEMA_JSON_INVALID"),
    ("seosmith:invalid_json_ld", "SCHEMA_JSON_LD_STRUCTURE"),
    ("rustyseo:crawl-missing-schema", "NO_JSON_LD"),
    ("rustyseo:page-structured-data", "NO_JSON_LD"),
    ("ansvisor:json-ld-presence", "NO_JSON_LD"),
    ("ansvisor:json-ld-validity", "SCHEMA_JSON_INVALID"),
    ("ansvisor:json-ld-validity", "SCHEMA_JSON_LD_STRUCTURE"),
    ("ansvisor:json-ld-relevance", "SCHEMA_NO_HIGH_VALUE_TYPE"),
    ("ansvisor:faq-schema", "SCHEMA_FAQ_MARKUP_ABSENT"),
    ("ansvisor:open-graph", "OG_TITLE_MISSING"),
    ("ansvisor:open-graph", "OG_DESCRIPTION_MISSING"),
    ("ansvisor:open-graph", "OG_IMAGE_MISSING"),
    ("ansvisor:open-graph", "SCHEMA_OG_TYPE_MISSING"),
    ("ansvisor:date-markup", "SCHEMA_DATE_MARKUP_MISSING"),
    ("ansvisor:twitter-card", "TWITTER_CARD_MISSING"),
    ("ansvisor:twitter-card", "SCHEMA_TWITTER_IMAGE_MISSING"),
];

/// The layout facts and rendered DOM of one page, when they were collected and usable.
fn page_sources<'a>(
    inputs: &'a SiteInputs,
    page: &CrawledPage,
) -> (Option<&'a LayoutFacts>, Option<&'a str>) {
    let Some(i) = page_index(inputs, page) else {
        return (None, None);
    };
    let layout = inputs
        .probes
        .layout
        .get(i)
        .filter(|l| l.error.is_none() && !l.layout_mode.is_empty());
    let rendered = inputs
        .probes
        .render
        .get(i)
        .filter(|r| r.ran && r.error.is_none() && !r.rendered_html.is_empty())
        .map(|r| r.rendered_html.as_str());
    (layout, rendered)
}

pub fn page_checks(inputs: &SiteInputs, page: &CrawledPage, _is_start: bool) -> Vec<Finding> {
    let mut out = Vec::new();
    if !is_ok(page) {
        return out;
    }
    let (layout, rendered) = page_sources(inputs, page);
    let doc = Doc::parse(page, rendered);
    let vis = Visible::new(page, layout, rendered);
    source::sources(&doc, page, &mut out);
    hygiene::high_value_type(&doc, page, &mut out);
    hygiene::og_type(page, &mut out);
    hygiene::twitter_image(page, &mut out);
    hygiene::date_markup(&doc, page, &mut out);
    source::visible_content(&doc, page, &vis, &mut out);
    types::structure(&doc, page, &mut out);
    types::article(&doc, page, &mut out);
    types::product(&doc, page, &mut out);
    types::local_business(&doc, page, &mut out);
    types::faq(&doc, page, &mut out);
    types::breadcrumb(&doc, page, &vis, &mut out);
    types::website_search(&doc, page, &mut out);
    types::organization(&doc, page, &mut out);
    types::video_object(&doc, page, &mut out);
    types::review(&doc, page, &mut out);
    types::required_fields(&doc, page, &mut out);
    types::rating_scope(&doc, page, &vis, &mut out);
    types::rating_range(&doc, page, &mut out);
    types::placeholders(&doc, page, &mut out);
    types::expected_type(&doc, page, &mut out);
    types::author(&doc, page, &mut out);
    types::entity_ids(&doc, page, &mut out);
    html::video(&doc, page, &mut out);
    html::structured_data_present(&doc, page, &mut out);
    out
}

pub fn site_checks(inputs: &SiteInputs) -> Vec<Finding> {
    let docs: Vec<Doc> = inputs
        .pages
        .iter()
        .filter(|p| is_ok(p))
        .map(|p| Doc::parse(p, page_sources(inputs, p).1))
        .collect();
    let mut out = Vec::new();
    if !docs.is_empty() {
        entity::site(&inputs.start_url, &docs, &mut out);
        hygiene::faq_markup(&docs, &mut out);
    }
    out
}

/// A warning about one page.
fn warn(code: &'static str, url: &str, message: String, penalized: bool) -> Finding {
    finding(
        CATEGORY,
        code,
        SignalSeverity::Warn,
        message,
        Some(url),
        penalized,
    )
}

/// A warning about the whole site.
fn warn_site(code: &'static str, message: String, penalized: bool) -> Finding {
    finding(
        CATEGORY,
        code,
        SignalSeverity::Warn,
        message,
        None,
        penalized,
    )
}

/// A failure about the whole site, for incumbents that rate the check an error.
fn fail_site(code: &'static str, message: String, penalized: bool) -> Finding {
    finding(
        CATEGORY,
        code,
        SignalSeverity::Fail,
        message,
        None,
        penalized,
    )
}
