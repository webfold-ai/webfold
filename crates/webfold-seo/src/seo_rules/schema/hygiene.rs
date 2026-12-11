//! Hygiene signals that the aggregate-score tools weigh without a penalty: a high-value type
//! among the page's markup, date markup, FAQ markup, Open Graph type, and the Twitter image.
//! Every finding here is advisory (`penalized: false`).

use super::graph::{is_iso_date, is_type, objects, text, types, Doc};
use super::{warn, warn_site};
use crate::dataset::markup::meta_tags;
use crate::seo_audit::{CrawledPage, Finding};
use crate::seo_rules::info;

/// Schema.org types that earn rich results, compared without case.
const HIGH_VALUE: &[&str] = &[
    "article",
    "newsarticle",
    "blogposting",
    "product",
    "faqpage",
    "howto",
    "recipe",
    "review",
    "qapage",
    "techarticle",
    "medicalwebpage",
    "event",
    "softwareapplication",
];

/// Warns when the page's structured data names types, but none of them is high-value.
pub fn high_value_type(doc: &Doc, page: &CrawledPage, out: &mut Vec<Finding>) {
    let all: Vec<String> = doc
        .nodes
        .iter()
        .flat_map(|m| types(m).into_iter().map(|t| t.to_ascii_lowercase()))
        .collect();
    if all.is_empty() || all.iter().any(|t| HIGH_VALUE.contains(&t.as_str())) {
        return;
    }
    let msg = format!(
        "Structured data names only {} and none of the high-value types",
        all.join(", ")
    );
    // An observation: no rich-result type applies to most pages, so its absence is not scored.
    out.push(info(
        super::CATEGORY,
        "SCHEMA_NO_HIGH_VALUE_TYPE",
        msg,
        Some(&page.url),
    ));
}

/// Warns when the page has some Open Graph tags but no `og:type`. The absence of all four is
/// covered by the core `OG_*_MISSING` codes.
pub fn og_type(page: &CrawledPage, out: &mut Vec<Finding>) {
    let metas = meta_tags(&page.html);
    let has = |k: &str| {
        metas
            .iter()
            .any(|(key, v)| key == k && !v.trim().is_empty())
    };
    let og_present = ["og:title", "og:description", "og:image"]
        .iter()
        .any(|k| has(k));
    if og_present && !has("og:type") {
        let msg = "Open Graph tags are present but og:type is missing".to_string();
        out.push(warn("SCHEMA_OG_TYPE_MISSING", &page.url, msg, false));
    }
}

/// Warns when the page has a Twitter card but no `twitter:image`.
pub fn twitter_image(page: &CrawledPage, out: &mut Vec<Finding>) {
    let metas = meta_tags(&page.html);
    let has = |k: &str| {
        metas
            .iter()
            .any(|(key, v)| key == k && !v.trim().is_empty())
    };
    if has("twitter:card") && !has("twitter:image") {
        let msg = "twitter:card is set but twitter:image is missing".to_string();
        out.push(warn("SCHEMA_TWITTER_IMAGE_MISSING", &page.url, msg, false));
    }
}

/// Warns when the page carries no date markup: a parseable JSON-LD date, a `time` element with a
/// `datetime`, or an article published or modified meta tag.
pub fn date_markup(doc: &Doc, page: &CrawledPage, out: &mut Vec<Finding>) {
    let json_date = doc.nodes.iter().any(|m| {
        ["datePublished", "dateModified"]
            .iter()
            .any(|k| text(m, k).is_some_and(is_iso_date))
    });
    let time_element = super::scan::events(&page.html).iter().any(|e| {
        matches!(e, super::scan::Ev::Open { name, attrs, .. }
            if name == "time" && super::scan::attr(attrs, "datetime").is_some_and(|d| !d.is_empty()))
    });
    let metas = meta_tags(&page.html);
    let meta_date = metas.iter().any(|(k, v)| {
        (k == "article:published_time" || k == "article:modified_time") && !v.trim().is_empty()
    });
    if !(json_date || time_element || meta_date) {
        let msg =
            "Page has no date markup (JSON-LD date, time element or article date meta)".to_string();
        out.push(warn("SCHEMA_DATE_MARKUP_MISSING", &page.url, msg, false));
    }
}

/// Site-level: no page has a FAQPage with at least two questions.
pub fn faq_markup(docs: &[Doc], out: &mut Vec<Finding>) {
    let found = docs.iter().any(|d| {
        d.nodes
            .iter()
            .any(|m| is_type(m, &["FAQPage"]) && objects(m.get("mainEntity")).len() >= 2)
    });
    if !found && !docs.is_empty() {
        let msg = "No page has FAQPage markup with at least two questions".to_string();
        out.push(warn_site("SCHEMA_FAQ_MARKUP_ABSENT", msg, false));
    }
}
