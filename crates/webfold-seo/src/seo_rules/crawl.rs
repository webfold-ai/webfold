//! Crawl rules: indexability, canonicals, hreflang, pagination, sitemap, robots.txt, and the
//! technical and redirect checks that read the same pages. Owned by one author at a time; see
//! `seo_rules/mod.rs` for the contract.
//!
//! Three submodules split the work by where the data lives:
//! - `page`: one page, judged from its own HTML and headers.
//! - `graph`: links between crawled pages (canonical, hreflang, pagination).
//! - `site`: robots.txt, the sitemap, index signals and the probes.
//!
//! The crawl's own pages and headers are judged directly. The probes add more: `probes.sitemaps`
//! (documents, lastmod, the status of listed URLs), `probes.linkscan` (redirect chains per hop,
//! subresources, inbound links and click depth) and `probes.net.url_shapes` (the upper-cased path
//! and the AMP twin). Each file below reads one of those sources and skips a fact that was not
//! collected.
//!
//! - `page`, `snippets`: one page, from its own HTML, headers and robots directives.
//! - `graph`: links between crawled pages (canonical, hreflang, pagination).
//! - `site`: robots.txt, the sitemap, index signals and the root probes.
//! - `sitemap_docs`: sitemap documents and listed URL statuses.
//! - `news_sitemap`: news sitemaps (the Google News extension).
//! - `redirects`, `resources`, `shapes`: redirects of pages, subresources and URL shapes.
//! - `reach`: inbound links, pagination links, and robots-blocked link targets.

use std::collections::HashMap;

use crate::crawl_plan::{host_of, normalize, resolve, Robots};
use crate::seo::SignalSeverity;
use crate::seo_audit::{CrawledPage, Finding, LinkTarget, SiteInputs};
use crate::seo_rules::{finding, header_of, is_ok};

pub mod aliases;
#[cfg(test)]
mod defect_tests;
mod graph;
mod news_sitemap;

/// The news-sitemap checks alone, so a test of the sitemap collector can prove that its
/// classification of a document reaches the rules (Orca item 782 review).
#[cfg(test)]
pub(crate) fn news_site_checks_for_test(inputs: &SiteInputs) -> Vec<Finding> {
    news_sitemap::site_checks(inputs)
}
mod no_js;
mod page;
#[cfg(test)]
mod probe_tests;
mod reach;
mod redirects;
mod refused;
mod resources;
mod shapes;
mod site;
mod sitemap_docs;
mod snippets;
#[cfg(test)]
mod tests;

/// Pairs of (incumbent rule id, our finding code). Codes are unique across the table, so an
/// incumbent that overlaps another shares its check with that code and is named in the report.
pub const COVERAGE: &[(&str, &str)] = &[
    // ansvisor canonical checks (same checks as the core canonical codes, or the crawl's own).
    ("ansvisor:canonical", "NO_CANONICAL"),
    ("ansvisor:canonical-other-host", "CANONICAL_CROSS_HOST"),
    ("ansvisor:canonical-noindex", "CANONICAL_TO_NOINDEX"),
    ("ansvisor:canonical-redirect", "CRAWL_CANONICAL_REDIRECT"),
    ("ansvisor:canonical-invalid", "CRAWL_CANONICAL_INVALID"),
    ("ansvisor:canonical-error-status", "CRAWL_CANONICAL_ERROR"),
    ("ansvisor:canonical-not-found", "CRAWL_CANONICAL_NOT_FOUND"),
    ("ansvisor:ai-bot-access", "AI_CRAWLER_BLOCKED"),
    ("canonry:site.reachability.down", "CRAWL_SITE_UNREACHABLE"),
    ("ansvisor:no-js-content", "CRAWL_NO_JS_CONTENT"),
    (
        "canonry:site.reachability.refused-address",
        "CRAWL_SITE_REFUSED_ADDRESS",
    ),
    ("seosmith:nosnippet", "CRAWL_NOSNIPPET"),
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
    // A permanent kind of move (http→https, www, trailing slash) answered with a temporary
    // status, per hop of every traced chain; the site-level probes above judge the start URL only.
    ("seomator:redirect-type", "REDIRECT_CHAIN_TEMPORARY"),
    // Claimed existing codes (core and this family).
    ("rustyseo:5xx-errors", "PAGE_HTTP_ERROR"),
    ("rustyseo:5xx-response", "PAGE_HTTP_ERROR"),
    ("rustyseo:crawl-404-errors", "PAGE_HTTP_ERROR"),
    ("rustyseo:crawl-404-response", "PAGE_HTTP_ERROR"),
    (
        "rustyseo:page-critical-http-status-issue",
        "PAGE_HTTP_ERROR",
    ),
    ("rustyseo:page-seo-score-status-code", "PAGE_HTTP_ERROR"),
    ("rustyseo:redirects-to-error-page", "PAGE_HTTP_ERROR"),
    ("seomator:technical-server-error", "PAGE_HTTP_ERROR"),
    ("seomator:technical-4xx-non-404", "PAGE_HTTP_ERROR"),
    ("seomator:technical-timeout", "PAGE_HTTP_ERROR"),
    ("seosmith:http_client_error", "PAGE_HTTP_ERROR"),
    ("seosmith:http_server_error", "PAGE_HTTP_ERROR"),
    ("seosmith:fetch_error", "PAGE_HTTP_ERROR"),
    ("squirrelscan:crawl/server-errors", "PAGE_HTTP_ERROR"),
    (
        "squirrelscan:crawl/home-page-unreachable",
        "PAGE_HTTP_ERROR",
    ),
    ("rustyseo:crawl-noindex-meta-robots", "NOINDEX"),
    ("rustyseo:crawl-noindex-pages", "NOINDEX"),
    ("rustyseo:page-indexability", "NOINDEX"),
    ("rustyseo:page-seo-score-indexability", "NOINDEX"),
    ("seosmith:noindex", "NOINDEX"),
    ("rustyseo:nofollow-pages", "NOFOLLOW"),
    (
        "rustyseo:noindex-x-robots-tag-header",
        "CRAWL_HEADER_NOINDEX",
    ),
    ("rustyseo:long-redirect-chains", "LINK_REDIRECT_CHAIN"),
    ("seosmith:redirect_chain", "LINK_REDIRECT_CHAIN"),
    ("seosmith:redirect_loop", "LINK_REDIRECT_CHAIN"),
    ("seomator:redirect-loop", "LINK_REDIRECT_CHAIN"),
    ("squirrelscan:crawl/redirect-chain", "LINK_REDIRECT_CHAIN"),
    ("seomator:redirect-broken", "LINK_BROKEN"),
    ("seomator:technical-404-page", "CRAWL_CUSTOM_404"),
    ("squirrelscan:crawl/soft-404", "TECH_SOFT_404"),
    ("seomator:technical-robots-txt-exists", "ROBOTS_MISSING"),
    ("squirrelscan:crawl/robots-txt", "ROBOTS_MISSING"),
    ("seomator:technical-sitemap-exists", "SITEMAP_MISSING"),
    ("squirrelscan:crawl/sitemap-exists", "SITEMAP_MISSING"),
    ("seomator:crawl-sitemap-in-robotstxt", "ROBOTS_NO_SITEMAP"),
    ("seomator:crawl-sitemap-orphan-urls", "SITEMAP_ORPHANS"),
    (
        "seomator:crawl-canonical-to-noindex",
        "CANONICAL_TO_NOINDEX",
    ),
    (
        "squirrelscan:crawl/rendered-signal-mismatch",
        "JS_CANONICAL_ADDED",
    ),
    (
        "squirrelscan:crawl/rendered-signal-mismatch",
        "JS_CANONICAL_CHANGED",
    ),
    (
        "squirrelscan:crawl/rendered-signal-mismatch",
        "JS_CANONICAL_REMOVED",
    ),
    (
        "squirrelscan:crawl/rendered-signal-mismatch",
        "JS_NOINDEX_ADDED",
    ),
    (
        "squirrelscan:crawl/rendered-signal-mismatch",
        "JS_TITLE_CHANGED",
    ),
    (
        "squirrelscan:crawl/rendered-signal-mismatch",
        "JS_H1_CHANGED",
    ),
    ("seosmith:sitemap_noindex", "CRAWL_NOINDEX_IN_SITEMAP"),
    (
        "squirrelscan:crawl/noindex-in-sitemap",
        "CRAWL_NOINDEX_IN_SITEMAP",
    ),
    ("seosmith:sitemap_blocked", "CRAWL_SITEMAP_DISALLOWED"),
    (
        "seosmith:sitemap_noncanonical",
        "CRAWL_SITEMAP_NON_CANONICAL",
    ),
    ("squirrelscan:crawl/sitemap-domain", "CRAWL_SITEMAP_DOMAIN"),
    (
        "squirrelscan:crawl/sitemap-coverage",
        "CRAWL_INDEXABLE_NOT_IN_SITEMAP",
    ),
    (
        "squirrelscan:crawl/pagination",
        "CRAWL_PAGINATION_CANONICAL",
    ),
    (
        "squirrelscan:crawl/robots-meta-conflict",
        "CRAWL_ROBOTS_NOINDEX_CONFLICT",
    ),
    (
        "squirrelscan:crawl/schema-noindex-conflict",
        "CRAWL_SCHEMA_NOINDEX_CONFLICT",
    ),
    ("squirrelscan:crawl/pdf-size", "CRAWL_PDF_SIZE"),
    (
        "rustyseo:blocked-by-robots-txt",
        "CRAWL_ROBOTS_BLOCKED_INDEXABLE",
    ),
    (
        "rustyseo:blocked-by-robots-txt",
        "CRAWL_ROBOTS_BLOCKED_LINK",
    ),
    (
        "rustyseo:robots-disallow-links",
        "CRAWL_ROBOTS_BLOCKED_LINK",
    ),
    ("seosmith:robots_blocked", "CRAWL_ROBOTS_BLOCKED_LINK"),
    ("seosmith:meta_refresh", "REDIRECT_META_REFRESH"),
    // Built here.
    ("rustyseo:3xx-errors", "CRAWL_PAGE_REDIRECTED"),
    ("rustyseo:redirect-chains-1-hop", "CRAWL_PAGE_REDIRECTED"),
    ("seosmith:http_redirect", "CRAWL_PAGE_REDIRECTED"),
    ("seosmith:http_redirect", "REDIRECT_RESOURCE"),
    ("seomator:redirect-resource", "REDIRECT_RESOURCE"),
    (
        "seomator:redirect-resource-chain",
        "REDIRECT_RESOURCE_CHAIN",
    ),
    (
        "seomator:redirect-resource-broken",
        "REDIRECT_RESOURCE_BROKEN",
    ),
    ("seomator:redirect-resource-loop", "REDIRECT_RESOURCE_LOOP"),
    ("seosmith:http_client_error", "CRAWL_RESOURCE_HTTP_ERROR"),
    ("seosmith:http_server_error", "CRAWL_RESOURCE_HTTP_ERROR"),
    ("seosmith:fetch_error", "CRAWL_RESOURCE_HTTP_ERROR"),
    ("seosmith:incorrect_media_type", "TECH_RESOURCE_MEDIA_TYPE"),
    (
        "seomator:redirect-case-normalization",
        "REDIRECT_CASE_NORMALIZATION",
    ),
    ("seomator:technical-amp-pairing", "TECH_AMP_PAIRING"),
    (
        "seomator:crawl-sitemap-url-limit",
        "CRAWL_SITEMAP_URL_LIMIT",
    ),
    (
        "seomator:crawl-sitemap-size-limit",
        "CRAWL_SITEMAP_SIZE_LIMIT",
    ),
    ("squirrelscan:crawl/sitemap-valid", "CRAWL_SITEMAP_INVALID"),
    ("seomator:technical-sitemap-valid", "CRAWL_SITEMAP_INVALID"),
    ("seomator:crawl-sitemap-lastmod", "CRAWL_SITEMAP_LASTMOD"),
    (
        "squirrelscan:crawl/sitemap-lastmod-churn",
        "CRAWL_SITEMAP_LASTMOD",
    ),
    (
        "seomator:crawl-sitemap-date-drift",
        "CRAWL_SITEMAP_LASTMOD_DRIFT",
    ),
    (
        "squirrelscan:crawl/sitemap-lastmod-drift",
        "CRAWL_SITEMAP_LASTMOD_DRIFT",
    ),
    (
        "seomator:crawl-sitemap-cross-duplicates",
        "CRAWL_SITEMAP_CROSS_DUPLICATES",
    ),
    ("seomator:crawl-sitemap-non-200", "CRAWL_SITEMAP_NON_200"),
    ("squirrelscan:crawl/sitemap-4xx", "CRAWL_SITEMAP_NON_200"),
    (
        "seomator:crawl-sitemap-non-200",
        "CRAWL_SITEMAP_REDIRECTING",
    ),
    ("seosmith:noimageindex", "CRAWL_NOIMAGEINDEX"),
    (
        "seosmith:pagination_not_linked",
        "CRAWL_PAGINATION_NOT_LINKED",
    ),
    (
        "seomator:crawl-pagination-isolated",
        "CRAWL_PAGINATION_ISOLATED",
    ),
    (
        "seomator:crawl-pagination-orphaned",
        "CRAWL_PAGINATION_ORPHANED",
    ),
    ("seomator:crawl-isolated-url", "CRAWL_ISOLATED_URL"),
    ("seosmith:canonical_chain", "CRAWL_CANONICAL_CHAIN"),
    ("seosmith:canonical_to_redirect", "CRAWL_CANONICAL_REDIRECT"),
];

pub fn page_checks(inputs: &SiteInputs, page: &CrawledPage, _is_start: bool) -> Vec<Finding> {
    let mut out = page::page_checks(page);
    snippets::page_checks(page, &mut out);
    no_js::no_js_findings(inputs, page, &mut out);
    out
}

pub fn site_checks(inputs: &SiteInputs) -> Vec<Finding> {
    let index = Index::new(inputs);
    let mut out = site::site_checks(inputs, &index);
    out.extend(graph::site_checks(&index));
    out.extend(sitemap_docs::site_checks(inputs, &index));
    out.extend(news_sitemap::site_checks(inputs));
    out.extend(reach::site_checks(inputs, &index));
    out.extend(redirects::site_checks(inputs));
    out.extend(resources::site_checks(inputs));
    out.extend(shapes::site_checks(inputs));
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
    /// Normalised URLs that redirect, from the link targets and from the link scan's traced
    /// chains (which also cover canonical and hreflang targets that no page links to).
    pub redirects: std::collections::HashSet<String>,
    /// Final status of every traced URL that no crawled page covers (canonical and hreflang targets),
    /// keyed by its normalised URL. `0` when the request failed.
    pub traced_status: HashMap<String, u16>,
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
        let redirects = inputs
            .link_targets
            .iter()
            .filter(|t| t.hops > 0)
            .map(|t| t.url.as_str())
            .chain(
                inputs
                    .probes
                    .linkscan
                    .chains
                    .iter()
                    .filter(|c| !c.hops.is_empty())
                    .map(|c| c.start.as_str()),
            )
            .filter_map(normalize)
            .collect();
        let traced_status = inputs
            .probes
            .linkscan
            .chains
            .iter()
            .filter_map(|c| normalize(&c.start).map(|k| (k, c.final_status)))
            .collect();
        Index {
            pages: &inputs.pages,
            by_key,
            link_targets: &inputs.link_targets,
            redirects,
            traced_status,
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
