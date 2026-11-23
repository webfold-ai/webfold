//! Crawl rules: indexability, canonicals, hreflang, pagination, sitemap, robots.txt, and the
//! technical and redirect checks that read the same pages. Owned by one author at a time; see
//! `seo_rules/mod.rs` for the contract.
//!
//! Three submodules split the work by where the data lives:
//! - `page`: one page, judged from its own HTML and headers.
//! - `graph`: links between crawled pages (canonical, hreflang, pagination).
//! - `site`: robots.txt, the sitemap, index signals and the probes.
//!
//! Only data the crawl already collects is used. Checks that need another request, or data the
//! crawl does not keep (sitemap lastmod, per-file sizes, per-hop redirect codes, XML bodies),
//! are not implemented here; the coverage report lists them.

use std::collections::HashMap;

use crate::crawl_plan::{host_of, normalize, resolve, Robots};
use crate::seo::SignalSeverity;
use crate::seo_audit::{CrawledPage, Finding, LinkTarget, SiteInputs};
use crate::seo_rules::{finding, header_of, is_ok};

mod graph;
mod page;
mod site;
#[cfg(test)]
mod tests;

/// Pairs of (incumbent rule id, our finding code). Codes are unique across the table, so an
/// incumbent that overlaps another shares its check with that code and is named in the report.
pub const COVERAGE: &[(&str, &str)] = &[
    ("squirrelscan:crawl/indexability", "CRAWL_HEADER_NOINDEX"),
    ("squirrelscan:crawl/html-size", "CRAWL_HTML_SIZE"),
    ("seomator:crawl-pdf-size", "CRAWL_PDF_SIZE"),
    (
        "seomator:crawl-schema-noindex-conflict",
        "CRAWL_SCHEMA_NOINDEX_CONFLICT",
    ),
    (
        "seomator:crawl-pagination-noindex",
        "CRAWL_PAGINATION_NOINDEX",
    ),
    (
        "seomator:crawl-pagination-canonical",
        "CRAWL_PAGINATION_CANONICAL",
    ),
    (
        "seomator:crawl-pagination-broken",
        "CRAWL_PAGINATION_BROKEN",
    ),
    ("seomator:crawl-pagination-loop", "CRAWL_PAGINATION_LOOP"),
    (
        "seomator:crawl-pagination-sequence",
        "CRAWL_PAGINATION_SEQUENCE",
    ),
    (
        "seomator:crawl-canonical-form-drift",
        "CRAWL_CANONICAL_FORM_DRIFT",
    ),
    (
        "squirrelscan:crawl/canonical-chain",
        "CRAWL_CANONICAL_PROTOCOL",
    ),
    (
        "squirrelscan:crawl/canonical-chain",
        "CRAWL_CANONICAL_REDIRECT_LIKE",
    ),
    ("seomator:crawl-canonical-chain", "CRAWL_CANONICAL_CHAIN"),
    ("seomator:crawl-canonical-loop", "CRAWL_CANONICAL_LOOP"),
    (
        "seomator:crawl-canonical-to-disallowed",
        "CRAWL_CANONICAL_TO_DISALLOWED",
    ),
    (
        "seomator:crawl-canonical-redirect",
        "CRAWL_CANONICAL_REDIRECT",
    ),
    (
        "seomator:crawl-hreflang-to-noindex",
        "CRAWL_HREFLANG_TO_NOINDEX",
    ),
    (
        "seomator:crawl-hreflang-to-disallowed",
        "CRAWL_HREFLANG_TO_DISALLOWED",
    ),
    (
        "seomator:crawl-hreflang-disallowed-target",
        "CRAWL_HREFLANG_DISALLOWED_TARGET",
    ),
    (
        "seomator:crawl-hreflang-incoming-conflict",
        "CRAWL_HREFLANG_INCOMING_CONFLICT",
    ),
    (
        "seomator:crawl-hreflang-reciprocity",
        "CRAWL_HREFLANG_RECIPROCITY",
    ),
    ("seomator:crawl-sitemap-domain", "CRAWL_SITEMAP_DOMAIN"),
    (
        "seomator:crawl-sitemap-duplicate-urls",
        "CRAWL_SITEMAP_DUPLICATES",
    ),
    (
        "seomator:crawl-sitemap-disallowed",
        "CRAWL_SITEMAP_DISALLOWED",
    ),
    (
        "seomator:crawl-sitemap-non-canonical",
        "CRAWL_SITEMAP_NON_CANONICAL",
    ),
    (
        "seomator:crawl-noindex-in-sitemap",
        "CRAWL_NOINDEX_IN_SITEMAP",
    ),
    (
        "seomator:crawl-indexable-not-in-sitemap",
        "CRAWL_INDEXABLE_NOT_IN_SITEMAP",
    ),
    (
        "squirrelscan:crawl/conflicting-index-signals",
        "CRAWL_CONFLICTING_INDEX_SIGNALS",
    ),
    (
        "seomator:crawl-indexability-conflict",
        "CRAWL_ROBOTS_NOINDEX_CONFLICT",
    ),
    (
        "squirrelscan:crawl/indexability-conflicts",
        "CRAWL_ROBOTS_BLOCKED_INDEXABLE",
    ),
    (
        "squirrelscan:crawl/all-noindex-pages",
        "CRAWL_NOINDEX_PAGES_SITE",
    ),
    (
        "squirrelscan:crawl/indexable-search-results",
        "CRAWL_SEARCH_RESULTS_INDEXABLE",
    ),
    ("seomator:crawl-crawl-delay", "CRAWL_CRAWL_DELAY"),
    (
        "seomator:crawl-blocked-resources",
        "CRAWL_BLOCKED_RESOURCES",
    ),
    ("seomator:crawl-blocked-images", "CRAWL_BLOCKED_IMAGES"),
    ("squirrelscan:crawl/custom-404", "CRAWL_CUSTOM_404"),
    (
        "squirrelscan:crawl/single-page-site",
        "CRAWL_SINGLE_PAGE_SITE",
    ),
    ("seomator:technical-robots-txt-valid", "TECH_ROBOTS_SYNTAX"),
    ("seomator:technical-url-structure", "TECH_URL_STRUCTURE"),
    ("seomator:technical-trailing-slash", "TECH_TRAILING_SLASH"),
    ("seomator:technical-www-redirect", "TECH_WWW_REDIRECT"),
    ("seomator:technical-soft-404", "TECH_SOFT_404"),
    ("seomator:technical-bad-content-type", "TECH_CONTENT_TYPE"),
    ("seomator:technical-empty-html", "TECH_EMPTY_HTML"),
    (
        "seomator:technical-form-get-method",
        "TECH_FORM_GET_PASSWORD",
    ),
    ("seomator:technical-duplicate-gtm", "TECH_DUPLICATE_GTM"),
    ("seomator:technical-duplicate-ga", "TECH_DUPLICATE_GA"),
    ("seomator:technical-consent-mode", "TECH_CONSENT_MODE"),
    ("seomator:redirect-meta-refresh", "REDIRECT_META_REFRESH"),
    ("seomator:redirect-http-refresh", "REDIRECT_HTTP_REFRESH"),
    ("seomator:redirect-javascript", "REDIRECT_JAVASCRIPT"),
    ("seomator:redirect-type", "REDIRECT_TYPE"),
];

pub fn page_checks(_inputs: &SiteInputs, page: &CrawledPage, _is_start: bool) -> Vec<Finding> {
    page::page_checks(page)
}

pub fn site_checks(inputs: &SiteInputs) -> Vec<Finding> {
    let index = Index::new(inputs);
    let mut out = site::site_checks(inputs, &index);
    out.extend(graph::site_checks(&index));
    out
}

/// Lookups shared by the site-level checks, built once per audit.
pub(super) struct Index<'a> {
    /// Every crawled page.
    pub pages: &'a [CrawledPage],
    /// Every crawled page by normalised URL.
    pub by_key: HashMap<String, &'a CrawledPage>,
    /// Every internal link target traced by the crawl.
    pub link_targets: &'a [LinkTarget],
    /// robots.txt as Googlebot reads it: its own group, else `*`.
    pub robots: Option<Robots>,
    /// Normalised sitemap URLs; `None` when no sitemap was found.
    pub sitemap: Option<std::collections::HashSet<String>>,
    /// Host of the start URL.
    pub start_host: String,
}

impl<'a> Index<'a> {
    fn new(inputs: &'a SiteInputs) -> Self {
        let mut by_key = HashMap::new();
        for page in &inputs.pages {
            if let Some(key) = normalize(&page.url) {
                by_key.entry(key).or_insert(page);
            }
        }
        Index {
            pages: &inputs.pages,
            by_key,
            link_targets: &inputs.link_targets,
            robots: inputs
                .robots_txt
                .as_deref()
                .map(|text| Robots::parse_for(text, "Googlebot")),
            sitemap: inputs
                .sitemap
                .as_ref()
                .map(|urls| urls.iter().filter_map(|url| normalize(url)).collect()),
            start_host: host_of(&inputs.start_url),
        }
    }

    /// Whether robots.txt keeps Googlebot off this URL.
    pub fn blocked(&self, url: &str) -> bool {
        self.robots
            .as_ref()
            .is_some_and(|robots| !robots.allows(&path_and_query(url)))
    }
}

/// Markers of a stock 404 page from a server or framework default (lowercase).
pub(super) const STOCK_404_MARKERS: [&str; 6] = [
    "<center>nginx",
    "<address>apache",
    "apache tomcat",
    "whitelabel error page",
    "cannot get /",
    "404 - file or directory not found",
];

/// Category shown for a finding, from the code prefix.
fn category(code: &str) -> &'static str {
    if code.starts_with("TECH_") {
        "technical"
    } else if code.starts_with("REDIRECT_") {
        "redirects"
    } else {
        "crawlability"
    }
}

/// Record one finding about a page (`Some(url)`) or the site (`None`).
pub(super) fn push(
    out: &mut Vec<Finding>,
    code: &'static str,
    severity: SignalSeverity,
    penalized: bool,
    url: Option<&str>,
    message: String,
) {
    out.push(finding(
        category(code),
        code,
        severity,
        message,
        url,
        penalized,
    ));
}

/// Path and query of a URL, always starting with `/`.
pub(super) fn path_and_query(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let tail = match rest.find(|c: char| matches!(c, '/' | '?' | '#')) {
        Some(i) => &rest[i..],
        None => "/",
    };
    let tail = tail.split('#').next().unwrap_or("");
    if tail.starts_with('/') {
        tail.to_string()
    } else {
        format!("/{tail}")
    }
}

/// Path of a URL, without the query.
pub(super) fn path_only(url: &str) -> String {
    path_and_query(url)
        .split('?')
        .next()
        .unwrap_or("/")
        .to_string()
}

/// Query string of a URL, without the `?`.
pub(super) fn query_of(url: &str) -> String {
    path_and_query(url)
        .split_once('?')
        .map_or_else(String::new, |(_, q)| q.to_string())
}

/// The URL without its fragment.
pub(super) fn trim_fragment(url: &str) -> &str {
    url.split('#').next().unwrap_or(url)
}

/// Lowercase scheme and host of a URL.
pub(super) fn scheme_host(url: &str) -> Option<(String, String)> {
    let (scheme, _) = url.split_once("://")?;
    Some((scheme.to_ascii_lowercase(), host_of(url)))
}

/// Whether the response is a successful HTML document. A missing Content-Type counts as HTML.
pub(super) fn is_html(page: &CrawledPage) -> bool {
    is_ok(page)
        && header_of(&page.headers, "content-type")
            .is_none_or(|ct| ct.to_ascii_lowercase().contains("html"))
}

/// Whether the robots meta tag keeps the page out of the index.
pub(super) fn meta_noindex(page: &CrawledPage) -> bool {
    page.analysis.robots.as_deref().is_some_and(|r| {
        r.split(',')
            .any(|d| matches!(d.trim().to_ascii_lowercase().as_str(), "noindex" | "none"))
    })
}

/// Whether any X-Robots-Tag header keeps the page out of the index, with or without an agent prefix.
pub(super) fn header_noindex(page: &CrawledPage) -> bool {
    page.headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("x-robots-tag"))
        .any(|(_, value)| {
            value.split(',').any(|d| {
                let d = d.trim().to_ascii_lowercase();
                let directive = d.rsplit(':').next().unwrap_or("").trim();
                matches!(directive, "noindex" | "none")
            })
        })
}

/// Whether the page is kept out of the index by a meta tag or a header.
pub(super) fn is_noindex(page: &CrawledPage) -> bool {
    meta_noindex(page) || header_noindex(page)
}

/// The canonical URL, resolved against the page.
pub(super) fn canonical_url(page: &CrawledPage) -> Option<String> {
    page.analysis
        .canonical
        .as_deref()
        .and_then(|c| resolve(&page.url, c))
}

/// Start tags of every `<name ...>` element in `html`, in document order.
pub(super) fn tags<'h>(html: &'h str, name: &str) -> Vec<&'h str> {
    let lower = html.to_ascii_lowercase();
    let open = format!("<{name}");
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = lower[from..].find(&open) {
        let start = from + i;
        let Some(end) = lower[start..].find('>') else {
            break;
        };
        let next = lower.as_bytes().get(start + open.len()).copied();
        if matches!(next, Some(b' ' | b'\t' | b'\n' | b'\r' | b'/' | b'>')) {
            out.push(&html[start..=start + end]);
        }
        from = start + end + 1;
    }
    out
}

/// Up to five items, comma separated, with a count of the rest.
pub(super) fn sample(items: &[String]) -> String {
    let shown: Vec<&str> = items.iter().take(5).map(String::as_str).collect();
    let more = items.len().saturating_sub(shown.len());
    if more == 0 {
        shown.join(", ")
    } else {
        format!("{} (+{more} more)", shown.join(", "))
    }
}
