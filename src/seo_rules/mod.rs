//! Rule families for the site audit. Each family owns one file and exposes the same two entry
//! points, so the audit runs them all the same way:
//!
//! - `page_checks(inputs, page, is_start)`: judges one crawled page.
//! - `site_checks(inputs)`: judges the site as a whole (robots, sitemap, probes, cross-page).
//!
//! Every family also exports `COVERAGE`: pairs of (incumbent rule id, our finding code). The
//! coverage table in `docs/SEO-COVERAGE.md` is built from those pairs, and a test checks that
//! finding codes are unique across families.

pub mod a11y;
pub mod content;
pub mod crawl;
pub mod fold;
pub mod geo;
pub mod links;
pub mod perf;
pub mod schema;
pub mod security;

use crate::seo::SignalSeverity;
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};

/// One HTTP response taken by a probe request, body truncated to 64 KiB.
#[derive(Debug, Clone, Default)]
pub struct Probe {
    pub url: String,
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Probe {
    pub fn header(&self, name: &str) -> Option<&str> {
        header_of(&self.headers, name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetKind {
    Image,
    Script,
    Stylesheet,
    Icon,
    Other,
}

/// A subresource of the start page, probed for status and headers.
#[derive(Debug, Clone)]
pub struct AssetProbe {
    pub kind: AssetKind,
    pub probe: Probe,
}

/// Requests made beyond the crawl. Each field is `None` or empty when that request was not made.
#[derive(Debug, Clone, Default)]
pub struct Probes {
    /// GET /robots.txt, any status.
    pub robots: Option<Probe>,
    /// GET /llms.txt, any status.
    pub llms_txt: Option<Probe>,
    /// GET /agents.md, any status.
    pub agents_md: Option<Probe>,
    /// GET /.well-known/security.txt, any status.
    pub security_txt: Option<Probe>,
    /// GET a path that should not exist, to see how the site answers unknown URLs.
    pub not_found: Option<Probe>,
    /// GET the http:// root without following redirects (only when the start URL is https).
    pub http_root: Option<Probe>,
    /// GET the other www/non-www origin without following redirects.
    pub www_variant: Option<Probe>,
    /// GET the start URL with its trailing slash toggled, without following redirects.
    pub trailing_slash: Option<Probe>,
    /// GET the start URL with `Accept: text/markdown`.
    pub markdown: Option<Probe>,
    /// GET /favicon.ico.
    pub favicon: Option<Probe>,
    /// GET a bounded list of paths that should not be public (.git, .env and similar).
    pub exposed: Vec<Probe>,
    /// Subresources of the start page (images, scripts, stylesheets, icons), bounded.
    pub assets: Vec<AssetProbe>,
    /// Per-page engine facts, index-aligned with `SiteInputs::pages` (empty when not rendered).
    pub render: Vec<crate::seo_probe::render::RenderFacts>,
    /// Per-page layout, computed-style and a11y-engine facts, index-aligned with the pages.
    pub layout: Vec<crate::seo_probe::layoutfacts::LayoutFacts>,
    /// Per-page modelled Core Web Vitals, index-aligned with the pages.
    pub vitals: Vec<crate::seo_probe::vitals::VitalsFacts>,
    /// Site-level network facts (TLS, HTTP version, compression, user-agent variants, well-known paths).
    pub net: crate::seo_probe::net::NetFacts,
    /// Detailed sitemap documents and the status of sitemap URLs.
    pub sitemaps: crate::seo_probe::sitemap::SitemapFacts,
    /// The threat list the audit was given (`AuditOptions::threat_list`), loaded once. None when none was given.
    pub threat_list: Option<security::threat_list::ThreatList>,
    /// Model-judged content quality (`AuditOptions::llm_quality`). Empty unless enabled.
    pub quality: content::quality::QualityFacts,
    /// Redirect chains, external links, per-page subresources and image sizes.
    pub linkscan: crate::seo_probe::linkscan::LinkScanFacts,
}

/// Run every family over the audit inputs.
pub fn run(inputs: &SiteInputs) -> Vec<Finding> {
    let mut out = Vec::new();
    for (i, page) in inputs.pages.iter().enumerate() {
        let is_start = i == 0;
        out.extend(a11y::page_checks(inputs, page, is_start));
        out.extend(content::page_checks(inputs, page, is_start));
        out.extend(crawl::page_checks(inputs, page, is_start));
        out.extend(geo::page_checks(inputs, page, is_start));
        out.extend(links::page_checks(inputs, page, is_start));
        out.extend(perf::page_checks(inputs, page, is_start));
        out.extend(schema::page_checks(inputs, page, is_start));
        out.extend(security::page_checks(inputs, page, is_start));
    }
    out.extend(a11y::site_checks(inputs));
    out.extend(content::site_checks(inputs));
    out.extend(crawl::site_checks(inputs));
    out.extend(geo::site_checks(inputs));
    out.extend(links::site_checks(inputs));
    out.extend(perf::site_checks(inputs));
    out.extend(schema::site_checks(inputs));
    out.extend(security::site_checks(inputs));
    out
}

/// Finding codes emitted outside the rule families, by `crate::seo` (per-page signals) and
/// `crate::seo_audit` (site-level checks and the rendered comparison). A family may list one of
/// these in its `COVERAGE` table to record that an incumbent rule is covered by it, and two
/// families may both do so. A family must not emit a finding with one of these codes.
pub const CORE_CODES: &[&str] = &[
    "AI_CRAWLER_BLOCKED",
    "AI_LLMS_TXT_MISSING",
    "CANONICAL_CROSS_HOST",
    "CANONICAL_TO_NOINDEX",
    "CANONICAL_TO_OTHER_URL",
    "DESC_TOO_LONG",
    "DESC_TOO_SHORT",
    "DUPLICATE_DESCRIPTION",
    "DUPLICATE_TITLE",
    "FAVICON_MISSING",
    "HREFLANG_DUPLICATE",
    "HREFLANG_INVALID_CODE",
    "HREFLANG_RELATIVE_URL",
    "HREFLANG_SELF_MISSING",
    "HREFLANG_X_DEFAULT_MISSING",
    "JS_CANONICAL_ADDED",
    "JS_CANONICAL_CHANGED",
    "JS_CANONICAL_REMOVED",
    "JS_CONTENT_ONLY_RENDERED",
    "JS_DESCRIPTION_CHANGED",
    "JS_H1_CHANGED",
    "JS_NOINDEX_ADDED",
    "JS_TITLE_CHANGED",
    "LANG_MISSING",
    "LINK_BROKEN",
    "LINK_REDIRECTED",
    "LINK_REDIRECT_CHAIN",
    "MISSING_DESC",
    "MISSING_H1",
    "MISSING_TITLE",
    "MULTIPLE_H1",
    "NOFOLLOW",
    "NOINDEX",
    "NO_CANONICAL",
    "NO_EXTERNAL_LINKS",
    "NO_JSON_LD",
    "NO_LINKS",
    "OG_DESCRIPTION_MISSING",
    "OG_IMAGE_MISSING",
    "OG_TITLE_MISSING",
    "PAGE_HTTP_ERROR",
    "ROBOTS_BLOCKS_SITE",
    "ROBOTS_MISSING",
    "ROBOTS_NO_SITEMAP",
    "SITEMAP_EMPTY",
    "SITEMAP_MISSING",
    "SITEMAP_ORPHANS",
    "THIN_CONTENT",
    "TITLE_TOO_LONG",
    "TITLE_TOO_SHORT",
    "TWITTER_CARD_MISSING",
];

/// Every (incumbent id, our code) pair across all families.
pub fn coverage() -> Vec<(&'static str, &'static str)> {
    [
        a11y::COVERAGE,
        content::COVERAGE,
        crawl::COVERAGE,
        geo::COVERAGE,
        links::COVERAGE,
        perf::COVERAGE,
        schema::COVERAGE,
        security::COVERAGE,
    ]
    .concat()
}

/// Alias groups of every family: (primary code, codes that report the same check). Read by
/// [`fold::fold_aliases`]. A code is in at most one group (a test checks it).
pub fn alias_groups() -> Vec<(&'static str, &'static [&'static str])> {
    [
        a11y::aliases::ALIAS_GROUPS,
        content::aliases::ALIAS_GROUPS,
        crawl::aliases::ALIAS_GROUPS,
        links::aliases::ALIAS_GROUPS,
        perf::aliases::ALIAS_GROUPS,
        security::aliases::ALIAS_GROUPS,
    ]
    .concat()
}

/// A finding about a page (`Some(url)`) or the site (`None`).
pub fn finding(
    category: &'static str,
    code: &'static str,
    severity: SignalSeverity,
    message: impl Into<String>,
    url: Option<&str>,
    penalized: bool,
) -> Finding {
    #[cfg(test)]
    catalogue_probe::record(category, code, severity, penalized);
    Finding {
        category,
        code,
        severity,
        message: message.into(),
        url: url.map(str::to_string),
        penalized,
        also: Vec::new(),
    }
}

/// Test-only record of what the rules emit, for checking the finding catalogue against the code.
///
/// With `WEBFOLD_SEO_CATALOGUE_DUMP` set to a file path, every finding a test builds is recorded and the file is
/// rewritten as `code<TAB>categories<TAB>highest severity<TAB>scored`, one line per code. `scripts/seo_catalogue.py`
/// reads it and corrects `seo_report/catalogue.rs`. Without the variable nothing is recorded.
#[cfg(test)]
pub(crate) mod catalogue_probe {
    use crate::seo::SignalSeverity;
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::{Mutex, OnceLock};

    type Seen = BTreeMap<&'static str, (BTreeSet<&'static str>, u8, bool)>;

    fn path() -> Option<&'static str> {
        static PATH: OnceLock<Option<String>> = OnceLock::new();
        PATH.get_or_init(|| std::env::var("WEBFOLD_SEO_CATALOGUE_DUMP").ok())
            .as_deref()
    }

    pub(crate) fn record(
        category: &'static str,
        code: &'static str,
        severity: SignalSeverity,
        penalized: bool,
    ) {
        let Some(path) = path() else {
            return;
        };
        static SEEN: Mutex<Seen> = Mutex::new(BTreeMap::new());
        let rank = match severity {
            SignalSeverity::Pass => 0,
            SignalSeverity::Warn => 1,
            SignalSeverity::Fail => 2,
        };
        let Ok(mut seen) = SEEN.lock() else {
            return;
        };
        let entry = seen.entry(code).or_default();
        let before = (entry.0.len(), entry.1, entry.2);
        entry
            .0
            .insert(crate::seo_score::canonical_category(category));
        entry.1 = entry.1.max(rank);
        entry.2 |= penalized;
        if before == (entry.0.len(), entry.1, entry.2) {
            return;
        }
        let mut out = String::new();
        for (code, (categories, rank, scored)) in seen.iter() {
            let categories: Vec<&str> = categories.iter().copied().collect();
            let severity = ["info", "warn", "fail"][*rank as usize];
            out.push_str(&format!(
                "{code}\t{}\t{severity}\t{scored}\n",
                categories.join("|")
            ));
        }
        let _ = std::fs::write(path, out);
    }
}

/// An observation that is reported and never scored: what an incumbent lists as an informational
/// entry (a tag manager is present, an alternate was seen). It has its own code; an informational
/// entry is never claimed against a warning or failure code.
pub fn info(
    category: &'static str,
    code: &'static str,
    message: impl Into<String>,
    url: Option<&str>,
) -> Finding {
    finding(category, code, SignalSeverity::Pass, message, url, false)
}

/// Case-insensitive lookup of one header value.
pub fn header_of<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// Index of `page` in `inputs.pages`, for reading the index-aligned per-page probe facts
/// (`probes.render`, `probes.layout`, `probes.vitals`).
pub fn page_index(inputs: &SiteInputs, page: &CrawledPage) -> Option<usize> {
    inputs.pages.iter().position(|p| p.url == page.url)
}

/// Whether a page is in the 2xx range.
pub fn is_ok(page: &CrawledPage) -> bool {
    (200..300).contains(&page.status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finding_codes_belong_to_one_family() {
        // One code may cover several incumbents inside its own family. A code that two families
        // both claim would double-count a single emitted finding, so that is rejected.
        let families: [(&str, &[(&str, &str)]); 8] = [
            ("a11y", a11y::COVERAGE),
            ("content", content::COVERAGE),
            ("crawl", crawl::COVERAGE),
            ("geo", geo::COVERAGE),
            ("links", links::COVERAGE),
            ("perf", perf::COVERAGE),
            ("schema", schema::COVERAGE),
            ("security", security::COVERAGE),
        ];
        let mut owner: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
        for (family, rows) in families {
            for (_, code) in rows {
                let prev = owner.insert(*code, family);
                assert!(
                    prev.is_none() || prev == Some(family) || CORE_CODES.contains(code),
                    "code {code} claimed by {prev:?} and {family}"
                );
            }
        }
    }

    #[test]
    fn alias_groups_name_known_codes_once() {
        let known: std::collections::HashSet<&str> = coverage()
            .iter()
            .map(|(_, code)| *code)
            .chain(CORE_CODES.iter().copied())
            .collect();
        let mut seen: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
        for (primary, aliases) in alias_groups() {
            for code in std::iter::once(primary).chain(aliases.iter().copied()) {
                assert!(
                    known.contains(code),
                    "{code} is in an alias group but in no coverage row"
                );
                if let Some(prev) = seen.insert(code, primary) {
                    panic!("{code} is in two alias groups: {prev} and {primary}");
                }
            }
        }
        for code in fold::UMBRELLA_CODES {
            assert!(
                known.contains(code),
                "umbrella {code} is in no coverage row"
            );
        }
    }

    #[test]
    fn coverage_pairs_name_an_incumbent_and_a_code() {
        for (incumbent, code) in coverage() {
            assert!(
                [
                    "seomator:",
                    "squirrelscan:",
                    "rustyseo:",
                    "seosmith:",
                    "lighthouse:",
                    "ansvisor:",
                    "oneglanse:",
                    "canonry:",
                ]
                .iter()
                .any(|prefix| incumbent.starts_with(prefix)),
                "{incumbent} has no source prefix"
            );
            assert!(
                !code.is_empty()
                    && code
                        .chars()
                        .all(|c| c.is_ascii_uppercase() || c == '_' || c.is_ascii_digit()),
                "{code} is not an upper snake code"
            );
        }
    }
}
