//! content rules. Owned by one author at a time; see `seo_rules/mod.rs` for the contract.
//!
//! The family covers the SEOmator `core-*`, `content-*`, `social-*` and `htmlval-*` rules and the
//! squirrelscan `core/*`, `content/*` and `social/*` rules, from the HTML, headers and crawl data
//! the audit already collects. Submodules:
//!
//! - `html`: a bounded tag reader (tokens, visible text, headings, element extents).
//! - `text`: word, date, readability, simhash and URL helpers.
//! - `page`: per-page core, canonical, robots, HTML validation and social checks.
//! - `markup`: per-page structure checks (headings, nesting, meta placement, hidden text, links).
//! - `prose`: per-page checks on visible copy (placeholders, markup leaks, dates, conversion).
//! - `site`: site-wide checks (duplicates, norms, drift, loops, divergence).

pub mod aliases;
mod ansvisor;
mod core_eeat;
mod html;
mod markup;
mod page;
mod product_opening;
mod prose;
pub mod quality;
mod readable;
mod site;
mod targets;
mod text;
mod visual;

use crate::seo::SignalSeverity;
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};
use crate::seo_rules::is_ok;

const CORE: &str = "core";
const CONTENT: &str = "content";
const SOCIAL: &str = "social";
const HTMLVAL: &str = "html_validation";

/// Pairs of (incumbent rule id, our finding code) this family covers.
pub const COVERAGE: &[(&str, &str)] = &[
    // SEOmator core-*
    ("seomator:core-title-present", "CORE_TITLE_PRESENT"),
    ("seomator:core-title-length", "CORE_TITLE_LENGTH"),
    (
        "seomator:core-description-present",
        "CORE_DESCRIPTION_PRESENT",
    ),
    (
        "seomator:core-description-length",
        "CORE_DESCRIPTION_LENGTH",
    ),
    ("seomator:core-canonical-present", "CORE_CANONICAL_PRESENT"),
    ("seomator:core-canonical-valid", "CORE_CANONICAL_VALID"),
    ("seomator:core-viewport-present", "CORE_VIEWPORT_PRESENT"),
    ("seomator:core-favicon-present", "CORE_FAVICON_PRESENT"),
    ("seomator:core-h1-present", "CORE_H1_PRESENT"),
    ("seomator:core-h1-single", "CORE_H1_SINGLE"),
    ("seomator:core-canonical-header", "CORE_CANONICAL_HEADER"),
    ("seomator:core-nosnippet", "CORE_NOSNIPPET"),
    ("seomator:core-robots-meta", "CORE_ROBOTS_META"),
    ("seomator:core-title-unique", "CORE_TITLE_UNIQUE"),
    (
        "seomator:core-canonical-conflicting",
        "CORE_CANONICAL_HEADER",
    ),
    (
        "seomator:core-canonical-to-homepage",
        "CORE_CANONICAL_TO_HOMEPAGE",
    ),
    (
        "seomator:core-canonical-http-mismatch",
        "CORE_CANONICAL_HTTP_MISMATCH",
    ),
    ("seomator:core-canonical-loop", "CORE_CANONICAL_LOOP"),
    (
        "seomator:core-canonical-to-noindex",
        "CORE_CANONICAL_TO_NOINDEX",
    ),
    (
        "seomator:core-canonical-outside-head",
        "CORE_CANONICAL_OUTSIDE_HEAD",
    ),
    (
        "seomator:core-canonical-attributes",
        "CORE_CANONICAL_ATTRIBUTES",
    ),
    (
        "seomator:core-canonical-multiple",
        "CORE_CANONICAL_MULTIPLE",
    ),
    (
        "seomator:core-canonical-external",
        "CORE_CANONICAL_EXTERNAL",
    ),
    (
        "seomator:core-robots-directive-mismatch",
        "CORE_ROBOTS_DIRECTIVE_MISMATCH",
    ),
    ("seomator:core-unavailable-after", "CORE_UNAVAILABLE_AFTER"),
    (
        "seomator:core-obsolete-robots-directives",
        "CORE_OBSOLETE_ROBOTS",
    ),
    (
        "seomator:core-canonical-fragment",
        "CORE_CANONICAL_FRAGMENT",
    ),
    // squirrelscan core/*
    ("squirrelscan:core/meta-title", "CORE_TITLE_PRESENT"),
    ("squirrelscan:core/meta-title", "CORE_TITLE_LENGTH"),
    (
        "squirrelscan:core/meta-description",
        "CORE_DESCRIPTION_PRESENT",
    ),
    (
        "squirrelscan:core/meta-description",
        "CORE_DESCRIPTION_LENGTH",
    ),
    ("squirrelscan:core/canonical", "CORE_CANONICAL_PRESENT"),
    ("squirrelscan:core/canonical", "CORE_CANONICAL_VALID"),
    (
        "squirrelscan:core/canonical-header",
        "CORE_CANONICAL_HEADER",
    ),
    (
        "squirrelscan:core/canonical-form-drift",
        "CORE_CANONICAL_FORM_DRIFT",
    ),
    ("squirrelscan:core/h1", "CORE_H1_PRESENT"),
    ("squirrelscan:core/h1", "CORE_H1_SINGLE"),
    ("squirrelscan:core/robots-meta", "CORE_ROBOTS_META"),
    ("squirrelscan:core/nosnippet", "CORE_NOSNIPPET"),
    ("squirrelscan:core/favicon", "CORE_FAVICON_PRESENT"),
    ("squirrelscan:core/title-unique", "CORE_TITLE_UNIQUE"),
    ("squirrelscan:core/doctype", "HTMLVAL_DOCTYPE"),
    ("squirrelscan:core/charset", "HTMLVAL_CHARSET"),
    // SEOmator content-*
    ("seomator:content-word-count", "CONTENT_WORD_COUNT"),
    (
        "seomator:content-keyword-stuffing",
        "CONTENT_KEYWORD_STUFFING",
    ),
    ("seomator:content-article-links", "CONTENT_ARTICLE_LINKS"),
    ("seomator:content-broken-html", "CONTENT_BROKEN_HTML"),
    ("seomator:content-meta-in-body", "CONTENT_META_IN_BODY"),
    ("seomator:content-mime-type", "CONTENT_MIME_TYPE"),
    (
        "seomator:content-duplicate-description",
        "CONTENT_DUPLICATE_DESCRIPTION",
    ),
    (
        "seomator:content-heading-hierarchy",
        "CONTENT_HEADING_HIERARCHY",
    ),
    ("seomator:content-heading-length", "CONTENT_HEADING_LENGTH"),
    ("seomator:content-heading-unique", "CONTENT_HEADING_UNIQUE"),
    (
        "seomator:content-text-html-ratio",
        "CONTENT_TEXT_HTML_RATIO",
    ),
    ("seomator:content-title-same-as-h1", "CONTENT_TITLE_SAME_H1"),
    (
        "seomator:content-title-same-as-description",
        "CONTENT_TITLE_SAME_DESCRIPTION",
    ),
    (
        "seomator:content-duplicate-exact",
        "CONTENT_DUPLICATE_EXACT",
    ),
    ("seomator:content-duplicate-near", "CONTENT_DUPLICATE_NEAR"),
    ("seomator:content-duplicate-h1", "CONTENT_DUPLICATE_H1"),
    ("seomator:content-mojibake", "CONTENT_MOJIBAKE"),
    (
        "seomator:content-unrendered-markup",
        "CONTENT_UNRENDERED_MARKUP",
    ),
    (
        "seomator:content-placeholder-text",
        "CONTENT_PLACEHOLDER_TEXT",
    ),
    (
        "seomator:content-stale-copyright",
        "CONTENT_STALE_COPYRIGHT",
    ),
    ("seomator:content-date-agreement", "CONTENT_DATE_AGREEMENT"),
    ("seomator:content-hidden-text", "CONTENT_HIDDEN_TEXT"),
    ("seomator:content-thin-vs-site", "CONTENT_THIN_VS_SITE"),
    ("seomator:content-title-pattern", "CONTENT_TITLE_PATTERN"),
    // squirrelscan content/*
    (
        "squirrelscan:content/h1-title-alignment",
        "CONTENT_H1_TITLE_ALIGNMENT",
    ),
    (
        "squirrelscan:content/heading-hierarchy",
        "CONTENT_HEADING_HIERARCHY",
    ),
    (
        "squirrelscan:content/heading-hierarchy",
        "CONTENT_HEADING_EMPTY",
    ),
    ("squirrelscan:content/word-count", "CONTENT_WORD_COUNT"),
    ("squirrelscan:content/duplicate-title", "CORE_TITLE_UNIQUE"),
    (
        "squirrelscan:content/duplicate-content",
        "CONTENT_DUPLICATE_EXACT",
    ),
    (
        "squirrelscan:content/near-duplicate",
        "CONTENT_DUPLICATE_NEAR",
    ),
    (
        "squirrelscan:content/duplicate-description",
        "CONTENT_DUPLICATE_DESCRIPTION",
    ),
    (
        "squirrelscan:content/keyword-stuffing",
        "CONTENT_KEYWORD_STUFFING",
    ),
    ("squirrelscan:content/broken-html", "CONTENT_BROKEN_HTML"),
    (
        "squirrelscan:content/article-links",
        "CONTENT_ARTICLE_LINKS",
    ),
    ("squirrelscan:content/meta-in-body", "CONTENT_META_IN_BODY"),
    ("squirrelscan:content/mime-type", "CONTENT_MIME_TYPE"),
    (
        "squirrelscan:content/placeholder-contact",
        "CONTENT_PLACEHOLDER_CONTACT",
    ),
    (
        "squirrelscan:content/conversion-path",
        "CONTENT_CONVERSION_PATH",
    ),
    (
        "squirrelscan:content/placeholder-text",
        "CONTENT_PLACEHOLDER_TEXT",
    ),
    (
        "squirrelscan:content/placeholder-text",
        "CONTENT_PLACEHOLDER_TITLE",
    ),
    (
        "squirrelscan:content/placeholder-media",
        "CONTENT_PLACEHOLDER_MEDIA",
    ),
    (
        "squirrelscan:content/common-misspellings",
        "CONTENT_COMMON_MISSPELLING",
    ),
    (
        "squirrelscan:content/stale-copyright",
        "CONTENT_STALE_COPYRIGHT",
    ),
    (
        "squirrelscan:content/stale-dated-copy",
        "CONTENT_STALE_DATED_COPY",
    ),
    (
        "squirrelscan:content/terminology-consistency",
        "CONTENT_TERMINOLOGY",
    ),
    ("squirrelscan:content/mojibake", "CONTENT_MOJIBAKE"),
    (
        "squirrelscan:content/thin-vs-site-norm",
        "CONTENT_THIN_VS_SITE",
    ),
    (
        "squirrelscan:content/voice-consistency",
        "CONTENT_VOICE_CONSISTENCY",
    ),
    (
        "squirrelscan:content/font-consistency",
        "CONTENT_FONT_SPRAWL",
    ),
    ("squirrelscan:content/typography", "CONTENT_TYPOGRAPHY"),
    (
        "squirrelscan:content/title-pattern-outlier",
        "CONTENT_TITLE_PATTERN",
    ),
    (
        "squirrelscan:content/truncation-artifacts",
        "CONTENT_TRUNCATION",
    ),
    (
        "squirrelscan:content/date-agreement",
        "CONTENT_DATE_AGREEMENT",
    ),
    (
        "squirrelscan:content/unrendered-markup",
        "CONTENT_UNRENDERED_MARKUP",
    ),
    ("squirrelscan:content/dev-leakage", "CONTENT_DEV_LEAKAGE"),
    ("squirrelscan:content/freshness", "CONTENT_FRESHNESS"),
    ("squirrelscan:content/author-info", "CONTENT_AUTHOR_INFO"),
    // SEOmator social-*
    ("seomator:social-og-title", "SOCIAL_OG_TITLE"),
    ("seomator:social-og-description", "SOCIAL_OG_DESCRIPTION"),
    ("seomator:social-og-image", "SOCIAL_OG_IMAGE"),
    ("seomator:social-meta-multiple", "SOCIAL_META_MULTIPLE"),
    (
        "seomator:social-twitter-attribute",
        "SOCIAL_TWITTER_ATTRIBUTE",
    ),
    ("seomator:social-duplicate-og", "SOCIAL_DUPLICATE_OG"),
    ("seomator:social-twitter-card", "SOCIAL_TWITTER_CARD"),
    ("seomator:social-og-url", "SOCIAL_OG_URL"),
    ("seomator:social-og-url-canonical", "SOCIAL_OG_URL_MATCH"),
    ("seomator:social-share-buttons", "SOCIAL_SHARE_BUTTONS"),
    ("seomator:social-profiles", "SOCIAL_PROFILES"),
    // squirrelscan social/*
    ("squirrelscan:core/og-tags", "SOCIAL_OG_TITLE"),
    ("squirrelscan:core/og-tags", "SOCIAL_OG_DESCRIPTION"),
    ("squirrelscan:core/og-tags", "SOCIAL_OG_IMAGE"),
    ("squirrelscan:core/twitter-cards", "SOCIAL_TWITTER_CARD"),
    (
        "squirrelscan:social/asset-divergence",
        "SOCIAL_ASSET_DIVERGENCE",
    ),
    ("squirrelscan:social/og-image-size", "SOCIAL_OG_IMAGE_SIZE"),
    ("squirrelscan:social/og-url-match", "SOCIAL_OG_URL_MATCH"),
    ("squirrelscan:social/social-profiles", "SOCIAL_PROFILES"),
    ("squirrelscan:social/share-buttons", "SOCIAL_SHARE_BUTTONS"),
    // SEOmator htmlval-*
    ("seomator:htmlval-missing-doctype", "HTMLVAL_DOCTYPE"),
    ("seomator:htmlval-missing-charset", "HTMLVAL_CHARSET"),
    ("seomator:htmlval-invalid-head", "HTMLVAL_INVALID_HEAD"),
    (
        "seomator:htmlval-noscript-in-head",
        "HTMLVAL_NOSCRIPT_IN_HEAD",
    ),
    ("seomator:htmlval-multiple-heads", "HTMLVAL_MULTIPLE_HEADS"),
    ("seomator:htmlval-size-limit", "HTMLVAL_SIZE_LIMIT"),
    ("seomator:htmlval-lorem-ipsum", "HTMLVAL_LOREM_IPSUM"),
    (
        "seomator:htmlval-multiple-titles",
        "HTMLVAL_MULTIPLE_TITLES",
    ),
    (
        "seomator:htmlval-multiple-descriptions",
        "HTMLVAL_MULTIPLE_DESCRIPTIONS",
    ),
    (
        "seomator:htmlval-title-outside-head",
        "HTMLVAL_TITLE_OUTSIDE_HEAD",
    ),
    ("seomator:htmlval-base-url", "HTMLVAL_BASE_URL"),
    ("seomator:htmlval-body-structure", "HTMLVAL_BODY_STRUCTURE"),
    // Second wave: SEOmator, squirrelscan, seosmith and RustySEO entries the family did not cover.
    ("seosmith:missing_title", "CORE_TITLE_PRESENT"),
    ("seosmith:short_title", "CORE_TITLE_LENGTH"),
    ("seosmith:long_title", "CORE_TITLE_LENGTH"),
    ("seosmith:missing_description", "CORE_DESCRIPTION_PRESENT"),
    ("seosmith:short_description", "CORE_DESCRIPTION_LENGTH"),
    ("seosmith:long_description", "CORE_DESCRIPTION_LENGTH"),
    ("seosmith:multiple_title_tags", "HTMLVAL_MULTIPLE_TITLES"),
    (
        "seosmith:multiple_description_tags",
        "HTMLVAL_MULTIPLE_DESCRIPTIONS",
    ),
    ("seosmith:missing_h1", "CORE_H1_PRESENT"),
    ("seosmith:heading_order", "CONTENT_HEADING_HIERARCHY"),
    ("seosmith:missing_language", "LANG_MISSING"),
    ("seosmith:little_content", "THIN_CONTENT"),
    ("seosmith:meta_in_body", "CONTENT_META_IN_BODY"),
    ("seosmith:multiple_canonicals", "CORE_CANONICAL_MULTIPLE"),
    ("seosmith:relative_canonical", "CORE_CANONICAL_VALID"),
    ("seosmith:canonical_mismatch", "CORE_CANONICAL_HEADER"),
    ("seosmith:duplicate_title", "CORE_TITLE_UNIQUE"),
    (
        "seosmith:duplicate_description",
        "CONTENT_DUPLICATE_DESCRIPTION",
    ),
    ("seosmith:duplicate_content", "CONTENT_DUPLICATE_EXACT"),
    ("seosmith:canonical_to_noindex", "CORE_CANONICAL_TO_NOINDEX"),
    ("seosmith:canonical_to_error", "CONTENT_CANONICAL_TO_ERROR"),
    ("seosmith:encoding_errors", "CONTENT_MOJIBAKE"),
    ("rustyseo:canonical-mismatch", "CANONICAL_TO_OTHER_URL"),
    (
        "rustyseo:canonicalised-to-another-url",
        "CANONICAL_TO_OTHER_URL",
    ),
    (
        "rustyseo:canonical-points-to-broken-page",
        "CONTENT_CANONICAL_TO_ERROR",
    ),
    ("rustyseo:crawl-canonical-missing", "CORE_CANONICAL_PRESENT"),
    ("rustyseo:crawl-non-canonical", "CORE_CANONICAL_PRESENT"),
    (
        "rustyseo:crawl-descriptions-160-chars",
        "CORE_DESCRIPTION_LENGTH",
    ),
    (
        "rustyseo:crawl-page-description-160-chars",
        "CORE_DESCRIPTION_LENGTH",
    ),
    (
        "rustyseo:page-meta-description-exceeds-160-chars",
        "CORE_DESCRIPTION_LENGTH",
    ),
    (
        "rustyseo:crawl-missing-description",
        "CORE_DESCRIPTION_PRESENT",
    ),
    (
        "rustyseo:crawl-missing-page-description",
        "CORE_DESCRIPTION_PRESENT",
    ),
    ("rustyseo:page-description", "CORE_DESCRIPTION_PRESENT"),
    (
        "rustyseo:page-seo-score-meta-description",
        "CORE_DESCRIPTION_PRESENT",
    ),
    (
        "rustyseo:page-seo-score-meta-description",
        "CORE_DESCRIPTION_LENGTH",
    ),
    ("rustyseo:crawl-missing-opengraph-tags", "SOCIAL_OG_TITLE"),
    ("rustyseo:crawl-missing-page-title", "CORE_TITLE_PRESENT"),
    ("rustyseo:page-title", "CORE_TITLE_PRESENT"),
    ("rustyseo:page-seo-score-title", "CORE_TITLE_PRESENT"),
    ("rustyseo:page-seo-score-title", "CORE_TITLE_LENGTH"),
    ("rustyseo:crawl-page-title-30-chars", "CORE_TITLE_LENGTH"),
    ("rustyseo:crawl-page-title-60-chars", "CORE_TITLE_LENGTH"),
    ("rustyseo:crawl-page-titles-30-chars", "CORE_TITLE_LENGTH"),
    ("rustyseo:crawl-page-titles-60-chars", "CORE_TITLE_LENGTH"),
    (
        "rustyseo:page-title-too-long-over-60-chars",
        "CORE_TITLE_LENGTH",
    ),
    ("rustyseo:duplicate-content", "CONTENT_DUPLICATE_SNIPPET"),
    ("rustyseo:duplicate-h1-tags", "CONTENT_DUPLICATE_H1"),
    (
        "rustyseo:duplicate-meta-descriptions",
        "CONTENT_DUPLICATE_DESCRIPTION",
    ),
    (
        "rustyseo:duplicated-descriptions",
        "CONTENT_DUPLICATE_DESCRIPTION",
    ),
    ("rustyseo:duplicate-title-tags", "CORE_TITLE_UNIQUE"),
    ("rustyseo:duplicated-titles", "CORE_TITLE_UNIQUE"),
    ("rustyseo:h1-missing", "CORE_H1_PRESENT"),
    ("rustyseo:missing-h1", "CORE_H1_PRESENT"),
    ("rustyseo:page-missing-h1-heading", "CORE_H1_PRESENT"),
    ("rustyseo:page-seo-score-h1", "CORE_H1_PRESENT"),
    ("rustyseo:multiple-h1-tags", "CORE_H1_SINGLE"),
    ("rustyseo:missing-html-lang-attribute", "LANG_MISSING"),
    (
        "rustyseo:multiple-canonical-tags",
        "CORE_CANONICAL_MULTIPLE",
    ),
    ("rustyseo:page-canonical", "CORE_CANONICAL_PRESENT"),
    ("rustyseo:page-charset", "HTMLVAL_CHARSET"),
    ("rustyseo:page-favicon", "CORE_FAVICON_PRESENT"),
    ("rustyseo:page-keyword-density", "CONTENT_KEYWORD_STUFFING"),
    ("rustyseo:page-opengraph", "SOCIAL_OG_IMAGE"),
    (
        "rustyseo:crawl-thin-content-300-words",
        "CONTENT_WORD_COUNT",
    ),
    (
        "rustyseo:page-seo-score-content-length",
        "CONTENT_WORD_COUNT",
    ),
    ("rustyseo:page-word-count", "CONTENT_WORD_COUNT"),
    ("rustyseo:page-repeated-headings", "CONTENT_HEADING_UNIQUE"),
    ("rustyseo:h2-missing", "CONTENT_H2_MISSING"),
    ("rustyseo:page-media-video", "CONTENT_NO_MEDIA"),
    ("rustyseo:page-reading-level", "CONTENT_READING_LEVEL"),
    ("rustyseo:page-reading-time", "CONTENT_READING_TIME"),
    ("rustyseo:page-content-structure", "CONTENT_UNSTRUCTURED"),
    (
        "seomator:content-title-pixel-width",
        "CONTENT_TITLE_PIXEL_WIDTH",
    ),
    (
        "seomator:content-description-pixel-width",
        "CONTENT_DESCRIPTION_PIXEL_WIDTH",
    ),
    ("seomator:content-reading-level", "CONTENT_READING_LEVEL"),
    (
        "seomator:social-og-image-reachable",
        "SOCIAL_OG_IMAGE_UNREACHABLE",
    ),
    ("seomator:social-og-image-size", "SOCIAL_OG_IMAGE_SIZE"),
    ("squirrelscan:content/color-sprawl", "CONTENT_COLOR_SPRAWL"),
    ("squirrelscan:content/hidden-text", "CONTENT_HIDDEN_TEXT"),
    (
        "squirrelscan:content/reading-level",
        "CONTENT_READING_LEVEL",
    ),
    // Ansvisor bands and the seosmith nosnippet check (see the module docs of each rule).
    ("ansvisor:h1-quality", "CONTENT_H1_QUALITY"),
    ("squirrelscan:content/quality", "CONTENT_QUALITY_LOW"),
    (
        "ansvisor:product-description-opening",
        "CONTENT_PRODUCT_DESCRIPTION_OPENING",
    ),
    ("ansvisor:h2-coverage", "CONTENT_H2_COVERAGE"),
    ("ansvisor:structural-depth", "CONTENT_HEADING_DEPTH"),
    ("ansvisor:length", "CONTENT_LENGTH_BAND"),
    ("ansvisor:lists", "CONTENT_LIST_COVERAGE"),
    ("ansvisor:tables", "CONTENT_TABLE_STRUCTURE"),
    ("ansvisor:youtube-embed", "CONTENT_YOUTUBE_EMBED_MISSING"),
    ("ansvisor:readability", "CONTENT_READABILITY_BAND"),
    ("ansvisor:meta-description", "DESC_TOO_SHORT"),
    ("ansvisor:meta-description", "DESC_TOO_LONG"),
    ("ansvisor:meta-description", "MISSING_DESC"),
    ("seosmith:nosnippet", "CORE_NOSNIPPET"),
];

/// Per-page view shared by the submodules: the parsed document, the page's robots directives
/// and a few facts about the page's place in the site.
struct Ctx<'a> {
    inputs: &'a SiteInputs,
    page: &'a CrawledPage,
    doc: html::Doc<'a>,
    is_start: bool,
    /// Canonical form of the site's homepage, `origin/`.
    homepage: String,
    today: (i32, u32, u32),
    /// Robots directives from `<meta name="robots">` tags, lowercased.
    meta_robots: Vec<String>,
    /// Robots directives from `X-Robots-Tag` headers (agent prefixes removed), lowercased.
    header_robots: Vec<String>,
    noindex: bool,
    /// Article, news or blog post by structured data or Open Graph type.
    article: bool,
}

impl<'a> Ctx<'a> {
    fn new(inputs: &'a SiteInputs, page: &'a CrawledPage, is_start: bool) -> Self {
        let doc = html::Doc::parse(&page.html);
        let meta_robots: Vec<String> = doc
            .opens("meta")
            .into_iter()
            .filter(|(_, t)| {
                t.attr("name")
                    .is_some_and(|n| n.eq_ignore_ascii_case("robots"))
            })
            .filter_map(|(_, t)| t.attr("content"))
            .flat_map(|v| directives(v))
            .collect();
        let header_robots: Vec<String> = page
            .headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case("x-robots-tag"))
            .flat_map(|(_, v)| directives(v))
            .collect();
        let noindex = meta_robots
            .iter()
            .chain(header_robots.iter())
            .any(|d| d == "noindex" || d == "none");
        let article = page.analysis.json_ld.iter().any(|b| {
            ["Article", "BlogPosting"]
                .iter()
                .any(|t| b.type_name.contains(t))
        }) || page
            .analysis
            .og
            .get("type")
            .is_some_and(|t| t.eq_ignore_ascii_case("article"));
        let homepage = text::origin_of(&page.url)
            .map(|o| text::norm_url(&format!("{o}/")))
            .unwrap_or_default();
        Ctx {
            inputs,
            page,
            doc,
            is_start,
            homepage,
            today: text::today(),
            meta_robots,
            header_robots,
            noindex,
            article,
        }
    }

    /// Whether the page's visible copy or markup is worth judging at all.
    fn judgeable(&self) -> bool {
        is_ok(self.page) && !self.page.html.trim().is_empty()
    }
}

/// Split a robots value into lowercase directives, dropping user-agent prefixes such as
/// `googlebot:` so `googlebot: noindex` reads as `noindex`.
fn directives(value: &str) -> Vec<String> {
    const KNOWN: [&str; 4] = [
        "max-snippet",
        "max-image-preview",
        "max-video-preview",
        "unavailable_after",
    ];
    value
        .split(|c: char| c == ',' || c.is_whitespace())
        .map(|t| t.trim().to_ascii_lowercase())
        .filter(|t| !t.is_empty())
        .filter_map(|t| match t.split_once(':') {
            // `googlebot: noindex` splits into an agent token and a directive token; the bare
            // agent token carries nothing.
            Some((head, rest)) if !KNOWN.contains(&head) => {
                (!rest.is_empty()).then(|| rest.to_string())
            }
            _ => Some(t),
        })
        .collect()
}

fn push(
    out: &mut Vec<Finding>,
    severity: SignalSeverity,
    category: &'static str,
    code: &'static str,
    message: impl Into<String>,
    url: Option<&str>,
    penalized: bool,
) {
    out.push(crate::seo_rules::finding(
        category, code, severity, message, url, penalized,
    ));
}

/// A Warn finding on a page (`url` set) or the site (`url` `None`).
fn warn(
    out: &mut Vec<Finding>,
    category: &'static str,
    code: &'static str,
    message: impl Into<String>,
    url: Option<&str>,
    penalized: bool,
) {
    push(
        out,
        SignalSeverity::Warn,
        category,
        code,
        message,
        url,
        penalized,
    );
}

/// A Fail finding on a page (`url` set) or the site (`url` `None`).
fn fail(
    out: &mut Vec<Finding>,
    category: &'static str,
    code: &'static str,
    message: impl Into<String>,
    url: Option<&str>,
    penalized: bool,
) {
    push(
        out,
        SignalSeverity::Fail,
        category,
        code,
        message,
        url,
        penalized,
    );
}

/// Run every per-page content-family check over one crawled page.
pub fn page_checks(inputs: &SiteInputs, page: &CrawledPage, is_start: bool) -> Vec<Finding> {
    let ctx = Ctx::new(inputs, page, is_start);
    let mut out = Vec::new();
    // Response type applies to every 2xx response, HTML or not.
    if is_ok(page) {
        markup::mime_type(&ctx, &mut out);
    }
    if ctx.judgeable() {
        page::run(&ctx, &mut out);
        markup::run(&ctx, &mut out);
        ansvisor::run(&ctx, &mut out);
        prose::run(&ctx, &mut out);
        readable::run(&ctx, &mut out);
        visual::page(&ctx, &mut out);
        core_eeat::run(&ctx, &mut out);
    }
    out.extend(quality::page_findings(inputs, page));
    out.extend(product_opening::page_findings(inputs, page));
    out
}

/// Run every site-wide content-family check over the whole crawl.
pub fn site_checks(inputs: &SiteInputs) -> Vec<Finding> {
    let mut out = Vec::new();
    site::run(inputs, &mut out);
    targets::run(inputs, &mut out);
    visual::site(inputs, &mut out);
    out.extend(quality::site_findings(inputs));
    out
}

#[cfg(test)]
mod defect_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo_rules::Probes;
    use std::collections::BTreeSet;

    /// Build a crawled page the way the audit does: analysis from the real analyzer, with the
    /// page's visible text as the markdown body.
    pub(super) fn test_page(url: &str, html: &str) -> CrawledPage {
        test_page_with(url, 200, html, Vec::new())
    }

    pub(super) fn test_page_with(
        url: &str,
        status: u16,
        html: &str,
        headers: Vec<(String, String)>,
    ) -> CrawledPage {
        let body = html::Doc::parse(html).visible();
        let analysis = crate::seo::analyze(url, url, &body, html);
        CrawledPage {
            final_url: None,
            url: url.to_string(),
            status,
            analysis,
            html: html.to_string(),
            headers,
            fetch_ms: 0,
            ..Default::default()
        }
    }

    pub(super) fn inputs(start: &str, pages: Vec<CrawledPage>) -> SiteInputs {
        SiteInputs {
            start_url: start.to_string(),
            pages,
            robots_txt: None,
            sitemap: None,
            llms_txt: false,
            link_targets: Vec::new(),
            extra_findings: Vec::new(),
            probes: Probes::default(),
        }
    }

    /// Codes of the findings, for assertions.
    pub(super) fn codes(findings: &[Finding]) -> BTreeSet<&'static str> {
        findings.iter().map(|f| f.code).collect()
    }

    /// A page body with enough text and structure to avoid unrelated findings.
    pub(super) fn healthy_body(extra: &str) -> String {
        let para = "This page explains the product in plain language for people who need it. ";
        format!(
            "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\">\
             <meta name=\"viewport\" content=\"width=device-width\">\
             <title>Healthy page for the product guide</title>\
             <meta name=\"description\" content=\"A description that is long enough to satisfy the length rule for search snippets, written as one full sentence for every reader.\">\
             <link rel=\"canonical\" href=\"https://example.com/page\">\
             <link rel=\"icon\" href=\"/favicon.ico\">\
             <meta property=\"og:title\" content=\"Healthy\"><meta property=\"og:description\" content=\"d\">\
             <meta property=\"og:image\" content=\"https://example.com/i.png\"><meta property=\"og:url\" content=\"https://example.com/page\">\
             <meta name=\"twitter:card\" content=\"summary\">\
             </head><body><h1>Healthy page heading</h1><p>{}</p>{extra}</body></html>",
            para.repeat(12)
        )
    }

    #[test]
    fn directives_strip_agent_prefixes() {
        assert_eq!(
            directives("googlebot: noindex, NOFOLLOW"),
            vec!["noindex", "nofollow"]
        );
        assert_eq!(directives("max-snippet:0"), vec!["max-snippet:0"]);
    }

    #[test]
    fn coverage_codes_are_prefixed() {
        for (id, code) in COVERAGE {
            assert!(
                id.contains(':') || id.contains('/'),
                "bad incumbent id {id}"
            );
            assert!(
                ["CORE_", "CONTENT_", "SOCIAL_", "HTMLVAL_"]
                    .iter()
                    .any(|p| code.starts_with(p))
                    || crate::seo_rules::CORE_CODES.contains(code),
                "code {code} lacks a family prefix"
            );
        }
    }

    #[test]
    fn healthy_page_has_no_core_findings() {
        let page = test_page("https://example.com/page", &healthy_body(""));
        let inputs = inputs("https://example.com/", vec![page.clone()]);
        let found = page_checks(&inputs, &page, false);
        let codes = codes(&found);
        assert!(!codes.contains("CORE_TITLE_PRESENT"), "{codes:?}");
        assert!(!codes.contains("HTMLVAL_DOCTYPE"), "{codes:?}");
        assert!(!codes.contains("CORE_H1_PRESENT"), "{codes:?}");
    }
}
