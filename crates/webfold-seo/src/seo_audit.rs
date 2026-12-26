//! Site-level SEO audit: judges a fetched crawl as a whole and turns the findings into scores.
//!
//! Everything here is pure. The caller fetches pages, robots.txt, the sitemap, llms.txt and
//! link targets, and passes the results in; `crate::mcp::site_audit` owns the network.
//!
//! Scoring lives in `crate::seo_score`: each finding is filed under a canonical category, each
//! category scores 100 minus 30 per distinct penalised fail code and 10 per distinct penalised
//! warn code, and the overall score is a weighted mean of the categories. A page that did not
//! return 2xx scores 0, so one page's problems never lower another page's score. The site score
//! is capped at 20 for a noindex start page or a robots.txt that blocks the site. Findings marked
//! `penalized: false` are reported but never change a score (AI crawler policy, one-hop
//! redirects): blocking a crawler is a choice, not a defect.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::crawl_plan::{host_of, normalize, resolve, Robots};
use crate::seo::{SeoAnalysis, SignalSeverity};
use crate::seo_score::{canonical_category, page_card, site_card, PageCard, Scores};

/// AI crawlers whose access to the site root is reported. Never penalised.
pub const AI_CRAWLERS: [&str; 6] = [
    "GPTBot",
    "ClaudeBot",
    "Google-Extended",
    "PerplexityBot",
    "CCBot",
    "Applebot-Extended",
];

/// One judged fact about the site or one page.
#[derive(Debug, Clone)]
pub struct Finding {
    pub category: &'static str,
    pub code: &'static str,
    pub severity: SignalSeverity,
    pub message: String,
    /// The page the finding is about; `None` for site-level findings.
    pub url: Option<String>,
    /// False when the finding is reported but does not change any score.
    pub penalized: bool,
    /// Codes of other findings folded into this one: each reports the same problem on the same
    /// page (see `crate::seo_rules::fold`). Empty when nothing was folded.
    pub also: Vec<&'static str>,
}

/// One page of the crawl, as fetched.
#[derive(Debug, Clone, Default)]
pub struct CrawledPage {
    pub url: String,
    /// Final HTTP status after redirects; 0 when the request failed outright.
    pub status: u16,
    pub analysis: SeoAnalysis,
    /// Raw response body, for rules that read the HTML directly.
    pub html: String,
    /// Response headers of the final response.
    pub headers: Vec<(String, String)>,
    /// Wall-clock time of the request in milliseconds, redirects included.
    pub fetch_ms: u64,
    /// The URL the response came from after redirects, when the backend reports it and it
    /// differs from `url`. `None` means no redirect was observed.
    pub final_url: Option<String>,
    /// The HTTP version the page was served over (`http/1.1`, `h2`, `h3`), when the backend
    /// reports it.
    pub protocol: Option<String>,
    /// Milliseconds from the request to the response headers, when the backend reports it.
    pub ttfb_ms: Option<u64>,
    /// The fetch layer's error text when the request failed outright (status 0), for example the
    /// hop guard's refusal of a non-public address. `None` when the request got a response.
    pub fetch_error: Option<String>,
}

/// One internal link target, traced through its redirect chain.
#[derive(Debug, Clone)]
pub struct LinkTarget {
    pub url: String,
    /// Final status after the trace; 0 when the request failed.
    pub status: u16,
    /// Redirects followed to reach `final_url`.
    pub hops: usize,
    pub final_url: String,
    /// Crawled pages that link to this target.
    pub sources: Vec<String>,
}

/// Everything the audit judges. A missing input is `None` or empty, never an error.
#[derive(Debug, Clone, Default)]
pub struct SiteInputs {
    pub start_url: String,
    pub pages: Vec<CrawledPage>,
    /// robots.txt body, when it was served with 2xx.
    pub robots_txt: Option<String>,
    /// URLs listed by the sitemap; `None` when no sitemap was found.
    pub sitemap: Option<Vec<String>>,
    pub llms_txt: bool,
    pub link_targets: Vec<LinkTarget>,
    /// Findings the caller computed itself (for example the JS-render comparison); scored like the rest.
    pub extra_findings: Vec<Finding>,
    /// Requests made beyond the crawl (robots, llms.txt, 404 page, http root, assets and so on).
    pub probes: crate::seo_rules::Probes,
}

#[derive(Debug, Clone)]
pub struct PageScore {
    pub url: String,
    pub status: u16,
    /// Weighted overall score of the page.
    pub score: u32,
    /// Penalised finding instances on the page.
    pub fails: usize,
    pub warns: usize,
    /// Score of each canonical category on the page.
    pub category_scores: Scores,
}

#[derive(Debug, Clone)]
pub struct SiteReport {
    pub score: u32,
    /// Site score of each canonical category.
    pub category_scores: Scores,
    /// Site score of each weighting bucket, the numbers behind `score` (`seo_score::site_buckets`).
    pub bucket_scores: Scores,
    pub pages: Vec<PageScore>,
    pub findings: Vec<Finding>,
    /// Penalised (fails, warns) instance counts per canonical category.
    pub categories: BTreeMap<&'static str, (usize, usize)>,
}

/// Judge a crawl and score it.
pub fn audit(inputs: &SiteInputs) -> SiteReport {
    let mut findings = Vec::new();
    site_findings(inputs, &mut findings);
    for page in &inputs.pages {
        page_findings(page, &mut findings);
    }
    cross_page_findings(inputs, &mut findings);
    link_findings(inputs, &mut findings);
    findings.extend(crate::seo_rules::run(inputs));
    findings.extend(inputs.extra_findings.iter().cloned());
    for f in &mut findings {
        f.category = canonical_category(f.category);
    }
    let findings = crate::seo_rules::fold::fold_aliases(findings);

    let cards: Vec<PageCard> = inputs
        .pages
        .iter()
        .map(|p| page_card(&p.url, p.status, &findings))
        .collect();
    let (score, category_scores) = site_card(&inputs.start_url, &cards, &findings);
    let bucket_scores = crate::seo_score::site_buckets(&cards, &findings);
    let pages: Vec<PageScore> = inputs
        .pages
        .iter()
        .zip(cards)
        .map(|(p, card)| page_score(p, card, &findings))
        .collect();

    let mut categories: BTreeMap<&'static str, (usize, usize)> = BTreeMap::new();
    for f in findings.iter().filter(|f| f.penalized) {
        let entry = categories.entry(f.category).or_insert((0, 0));
        match f.severity {
            SignalSeverity::Fail => entry.0 += 1,
            SignalSeverity::Warn => entry.1 += 1,
            SignalSeverity::Pass => {}
        }
    }
    SiteReport {
        score,
        category_scores,
        bucket_scores,
        pages,
        findings,
        categories,
    }
}

/// Client-side render differences: what the static HTML says versus what the rendered DOM says.
/// Both analyses must be of the same URL. Every finding is penalised.
pub fn js_render_findings(static_page: &SeoAnalysis, rendered: &SeoAnalysis) -> Vec<Finding> {
    let url = Some(static_page.url.as_str());
    let mut out = Vec::new();

    let (ts, tr) = (static_page.title.trim(), rendered.title.trim());
    if ts != tr {
        out.push(finding(
            "core",
            "JS_TITLE_CHANGED",
            SignalSeverity::Warn,
            format!("Title changes after JavaScript runs: \"{ts}\" → \"{tr}\""),
            url,
            true,
        ));
    }

    let (ds, dr) = (
        static_page.meta_description.trim(),
        rendered.meta_description.trim(),
    );
    if ds != dr {
        out.push(finding(
            "core",
            "JS_DESCRIPTION_CHANGED",
            SignalSeverity::Warn,
            "Meta description changes after JavaScript runs".to_string(),
            url,
            true,
        ));
    }

    let h1 = |a: &SeoAnalysis| a.headings.iter().filter(|h| h.level == 1).count();
    if h1(static_page) != h1(rendered) {
        out.push(finding(
            "core",
            "JS_H1_CHANGED",
            SignalSeverity::Warn,
            format!(
                "H1 count is {} in the HTML but {} after JavaScript runs",
                h1(static_page),
                h1(rendered)
            ),
            url,
            true,
        ));
    }

    match (&static_page.canonical, &rendered.canonical) {
        (None, Some(c)) => out.push(finding(
            "core",
            "JS_CANONICAL_ADDED",
            SignalSeverity::Warn,
            format!("JavaScript adds canonical {c}"),
            url,
            true,
        )),
        (Some(s), None) => out.push(finding(
            "core",
            "JS_CANONICAL_REMOVED",
            SignalSeverity::Warn,
            format!("JavaScript removes the canonical {s}"),
            url,
            true,
        )),
        (Some(s), Some(r)) if s != r => out.push(finding(
            "core",
            "JS_CANONICAL_CHANGED",
            SignalSeverity::Warn,
            format!("JavaScript changes the canonical from {s} to {r}"),
            url,
            true,
        )),
        _ => {}
    }

    if !has_noindex(static_page) && has_noindex(rendered) {
        out.push(finding(
            "crawlability",
            "JS_NOINDEX_ADDED",
            SignalSeverity::Fail,
            "JavaScript adds a noindex robots directive that the HTML does not have".to_string(),
            url,
            true,
        ));
    }

    if rendered.word_count >= 100 && static_page.word_count * 3 < rendered.word_count {
        out.push(finding(
            "content",
            "JS_CONTENT_ONLY_RENDERED",
            SignalSeverity::Warn,
            format!(
                "{} of {} words appear only after JavaScript runs",
                rendered.word_count - static_page.word_count,
                rendered.word_count
            ),
            url,
            true,
        ));
    }

    out
}

// ─────────────────────────────────────────────────────────────────────────────
// Findings
// ─────────────────────────────────────────────────────────────────────────────

fn finding(
    category: &'static str,
    code: &'static str,
    severity: SignalSeverity,
    message: impl Into<String>,
    url: Option<&str>,
    penalized: bool,
) -> Finding {
    #[cfg(test)]
    crate::seo_rules::catalogue_probe::record(category, code, severity, penalized);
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

fn site_findings(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    match inputs.robots_txt.as_deref() {
        None => out.push(finding(
            "crawlability",
            "ROBOTS_MISSING",
            SignalSeverity::Warn,
            "No robots.txt is served at the site root",
            None,
            true,
        )),
        Some(text) => {
            if !Robots::parse_for(text, "*").allows("/") {
                out.push(finding(
                    "crawlability",
                    "ROBOTS_BLOCKS_SITE",
                    SignalSeverity::Fail,
                    "robots.txt disallows the site root for crawlers without their own rules",
                    None,
                    true,
                ));
            }
            if Robots::parse(text).sitemaps.is_empty() {
                out.push(finding(
                    "crawlability",
                    "ROBOTS_NO_SITEMAP",
                    SignalSeverity::Warn,
                    "robots.txt does not name a Sitemap",
                    None,
                    true,
                ));
            }
            for agent in AI_CRAWLERS {
                if !Robots::parse_for(text, agent).allows("/") {
                    out.push(finding(
                        "ai_readiness",
                        "AI_CRAWLER_BLOCKED",
                        SignalSeverity::Warn,
                        format!("robots.txt disallows {agent} from the site root"),
                        None,
                        false,
                    ));
                }
            }
        }
    }

    match &inputs.sitemap {
        None => out.push(finding(
            "crawlability",
            "SITEMAP_MISSING",
            SignalSeverity::Warn,
            "No sitemap was found in robots.txt or at /sitemap.xml",
            None,
            true,
        )),
        Some(urls) if urls.is_empty() => out.push(finding(
            "crawlability",
            "SITEMAP_EMPTY",
            SignalSeverity::Warn,
            "The sitemap lists no URLs",
            None,
            true,
        )),
        Some(urls) => {
            let linked = linked_targets(&inputs.pages);
            let crawled: HashSet<String> = inputs
                .pages
                .iter()
                .filter_map(|p| normalize(&p.url))
                .collect();
            let orphans: Vec<&str> = urls
                .iter()
                .map(String::as_str)
                .filter(|u| {
                    normalize(u).is_some_and(|k| !linked.contains(&k) && !crawled.contains(&k))
                })
                .collect();
            if !orphans.is_empty() {
                let examples: Vec<&str> = orphans.iter().copied().take(5).collect();
                out.push(finding(
                    "links",
                    "SITEMAP_ORPHANS",
                    SignalSeverity::Warn,
                    format!(
                        "{} sitemap URL(s) are not linked from any crawled page, e.g. {}",
                        orphans.len(),
                        examples.join(", ")
                    ),
                    None,
                    true,
                ));
            }
        }
    }

    if !inputs.llms_txt {
        out.push(finding(
            "ai_readiness",
            "AI_LLMS_TXT_MISSING",
            SignalSeverity::Warn,
            "No /llms.txt is served at the site root",
            None,
            true,
        ));
    }
}

fn page_findings(page: &CrawledPage, out: &mut Vec<Finding>) {
    if !(200..300).contains(&page.status) {
        let message = if page.status == 0 {
            "The request failed".to_string()
        } else {
            format!("Returned HTTP {}", page.status)
        };
        out.push(finding(
            "crawlability",
            "PAGE_HTTP_ERROR",
            SignalSeverity::Fail,
            message,
            Some(page.url.as_str()),
            true,
        ));
        return;
    }
    for sig in &page.analysis.signals {
        if sig.severity == SignalSeverity::Pass {
            continue;
        }
        out.push(finding(
            category_of(sig.code),
            sig.code,
            sig.severity,
            sig.message.clone(),
            Some(page.url.as_str()),
            true,
        ));
    }
}

fn cross_page_findings(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    let ok: Vec<&CrawledPage> = inputs
        .pages
        .iter()
        .filter(|p| (200..300).contains(&p.status))
        .collect();
    let by_key: HashMap<String, &CrawledPage> = inputs
        .pages
        .iter()
        .filter_map(|p| normalize(&p.url).map(|k| (k, p)))
        .collect();

    for page in ok.iter().copied() {
        let Some(canon_raw) = page.analysis.canonical.as_deref() else {
            continue;
        };
        let Some(canon) = resolve(&page.url, canon_raw) else {
            continue;
        };
        let canon_key = normalize(&canon).unwrap_or_else(|| canon.clone());
        let own_key = normalize(&page.url).unwrap_or_default();
        if canon_key != own_key {
            out.push(finding(
                "core",
                "CANONICAL_TO_OTHER_URL",
                SignalSeverity::Warn,
                format!("Canonical points to {canon}"),
                Some(page.url.as_str()),
                true,
            ));
        }
        if host_of(&canon) != host_of(&page.url) {
            out.push(finding(
                "core",
                "CANONICAL_CROSS_HOST",
                SignalSeverity::Warn,
                format!("Canonical is on another host: {canon}"),
                Some(page.url.as_str()),
                true,
            ));
        }
        if let Some(target) = by_key.get(&canon_key) {
            if has_noindex(&target.analysis) {
                out.push(finding(
                    "crawlability",
                    "CANONICAL_TO_NOINDEX",
                    SignalSeverity::Fail,
                    format!(
                        "Canonical {canon} is noindex, so search engines discard this canonical"
                    ),
                    Some(page.url.as_str()),
                    true,
                ));
            }
        }
    }

    duplicates(
        &ok,
        title_of,
        "DUPLICATE_TITLE",
        "Title is shared with other crawled pages",
        out,
    );
    duplicates(
        &ok,
        description_of,
        "DUPLICATE_DESCRIPTION",
        "Meta description is shared with other crawled pages",
        out,
    );
}

fn duplicates(
    pages: &[&CrawledPage],
    text: fn(&SeoAnalysis) -> &str,
    code: &'static str,
    what: &str,
    out: &mut Vec<Finding>,
) {
    let mut groups: HashMap<&str, Vec<&str>> = HashMap::new();
    for page in pages.iter().copied() {
        let t = text(&page.analysis);
        if !t.is_empty() {
            groups.entry(t).or_default().push(page.url.as_str());
        }
    }
    for urls in groups.values().filter(|u| u.len() > 1) {
        for url in urls.iter().copied() {
            out.push(finding(
                "core",
                code,
                SignalSeverity::Warn,
                format!("{what} ({} other page(s))", urls.len() - 1),
                Some(url),
                true,
            ));
        }
    }
}

fn link_findings(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    for target in &inputs.link_targets {
        let broken = target.status == 0 || target.status >= 400;
        let unresolved = (300..400).contains(&target.status);
        for source in &target.sources {
            if broken {
                let message = if target.status == 0 {
                    format!("Links to {}, which could not be reached", target.url)
                } else {
                    format!(
                        "Links to {}, which returns HTTP {}",
                        target.url, target.status
                    )
                };
                out.push(finding(
                    "links",
                    "LINK_BROKEN",
                    SignalSeverity::Warn,
                    message,
                    Some(source.as_str()),
                    true,
                ));
            } else if target.hops >= 2 || unresolved {
                out.push(finding(
                    "links",
                    "LINK_REDIRECT_CHAIN",
                    SignalSeverity::Warn,
                    format!(
                        "Links to {}, which redirects {} time(s) before reaching {}",
                        target.url, target.hops, target.final_url
                    ),
                    Some(source.as_str()),
                    true,
                ));
            } else if target.hops == 1 {
                out.push(finding(
                    "links",
                    "LINK_REDIRECTED",
                    SignalSeverity::Warn,
                    format!(
                        "Links to {}, which redirects to {}",
                        target.url, target.final_url
                    ),
                    Some(source.as_str()),
                    false,
                ));
            }
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Scoring
// ─────────────────────────────────────────────────────────────────────────────

fn tally<'a>(findings: impl Iterator<Item = &'a Finding>) -> (usize, usize) {
    findings
        .filter(|f| f.penalized)
        .fold((0, 0), |(fails, warns), f| match f.severity {
            SignalSeverity::Fail => (fails + 1, warns),
            SignalSeverity::Warn => (fails, warns + 1),
            SignalSeverity::Pass => (fails, warns),
        })
}

fn page_score(page: &CrawledPage, card: PageCard, findings: &[Finding]) -> PageScore {
    let (fails, warns) = tally(
        findings
            .iter()
            .filter(|f| f.url.as_deref() == Some(page.url.as_str())),
    );
    PageScore {
        url: page.url.clone(),
        status: page.status,
        score: card.score,
        fails,
        warns,
        category_scores: card.categories,
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Helpers
// ─────────────────────────────────────────────────────────────────────────────

/// Which category a per-page signal code belongs to.
fn category_of(code: &str) -> &'static str {
    if code.starts_with("OG_") || code.starts_with("TWITTER_") {
        "social"
    } else if code.starts_with("HREFLANG_") || code.starts_with("LANG_") {
        "i18n"
    } else if code == "NOINDEX" || code == "NOFOLLOW" {
        "crawlability"
    } else if code.contains("JSON_LD") {
        "structured_data"
    } else if code.contains("LINK") {
        "links"
    } else if code.contains("CONTENT") || code.contains("WORD") {
        "content"
    } else {
        "core"
    }
}

fn has_noindex(a: &SeoAnalysis) -> bool {
    a.robots.as_deref().is_some_and(|r| {
        r.to_ascii_lowercase()
            .split(',')
            .map(str::trim)
            .any(|d| d == "noindex" || d == "none")
    })
}

fn title_of(a: &SeoAnalysis) -> &str {
    a.title.trim()
}

fn description_of(a: &SeoAnalysis) -> &str {
    a.meta_description.trim()
}

/// Normalised URLs that some crawled page links to, excluding a page's own self-links.
fn linked_targets(pages: &[CrawledPage]) -> HashSet<String> {
    let mut linked = HashSet::new();
    for page in pages {
        let own = normalize(&page.url).unwrap_or_default();
        for link in page.analysis.links.iter().filter(|l| l.internal) {
            let Some(target) = resolve(&page.url, &link.href).and_then(|t| normalize(&t)) else {
                continue;
            };
            if target != own {
                linked.insert(target);
            }
        }
    }
    linked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo::SeoSignal;

    fn page(url: &str, status: u16) -> CrawledPage {
        CrawledPage {
            url: url.into(),
            status,
            analysis: SeoAnalysis {
                url: url.into(),
                resolved_url: url.into(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn with_signal(
        mut p: CrawledPage,
        severity: SignalSeverity,
        code: &'static str,
    ) -> CrawledPage {
        p.analysis.signals.push(SeoSignal {
            severity,
            code,
            message: code.into(),
        });
        p
    }

    fn healthy(pages: Vec<CrawledPage>) -> SiteInputs {
        SiteInputs {
            start_url: pages[0].url.clone(),
            pages,
            robots_txt: Some(
                "User-agent: *\nAllow: /\nSitemap: https://ex.test/sitemap.xml\n".to_string(),
            ),
            sitemap: Some(vec!["https://ex.test/".to_string()]),
            llms_txt: true,
            link_targets: vec![],
            extra_findings: vec![],
            probes: Default::default(),
        }
    }

    #[test]
    fn page_penalties_do_not_leak_between_pages() {
        // The rule families add findings to these bare fixtures, so the exact numbers are not
        // fixed here. The invariant: page B's score and category scores are the same whether or
        // not page A carries its own findings, and page A's own category is lower.
        let a_loaded = with_signal(
            page("https://ex.test/", 200),
            SignalSeverity::Fail,
            "X_FAIL",
        );
        let a_loaded = with_signal(a_loaded, SignalSeverity::Warn, "X_WARN");
        let a_loaded = with_signal(a_loaded, SignalSeverity::Warn, "X_WARN2");
        let a_clean = page("https://ex.test/", 200);
        let b = page("https://ex.test/b", 200);
        let loaded = audit(&healthy(vec![a_loaded, b.clone()]));
        let clean = audit(&healthy(vec![a_clean, b]));
        assert!(loaded.pages[0].fails >= 1, "page A carries its own fail");
        assert_eq!(loaded.pages[1].score, clean.pages[1].score);
        assert_eq!(
            loaded.pages[1].category_scores,
            clean.pages[1].category_scores
        );
        assert!(loaded.pages[0].category_scores["core"] < 100);
        assert_eq!(clean.pages[0].category_scores["core"], 100);
    }

    #[test]
    fn audit_files_every_finding_under_a_canonical_category() {
        let report = audit(&healthy(vec![
            page("https://ex.test/", 200),
            page("https://ex.test/x", 404),
        ]));
        assert!(!report.findings.is_empty());
        for f in &report.findings {
            assert!(
                crate::seo_score::CATEGORY_IDS.contains(&f.category),
                "{} is canonical",
                f.category
            );
        }
        for key in report.categories.keys() {
            assert!(crate::seo_score::CATEGORY_IDS.contains(key), "{key}");
        }
        assert_eq!(
            report.category_scores.len(),
            crate::seo_score::CATEGORY_IDS.len()
        );
    }

    #[test]
    fn failed_page_scores_zero() {
        let report = audit(&healthy(vec![
            page("https://ex.test/", 200),
            page("https://ex.test/x", 404),
        ]));
        assert_eq!(report.pages[1].score, 0);
        assert!(report
            .findings
            .iter()
            .any(|f| f.code == "PAGE_HTTP_ERROR" && f.url.as_deref() == Some("https://ex.test/x")));
    }

    #[test]
    fn blanket_disallow_fails_site_and_ai_blocks_are_reported_only() {
        let mut inputs = healthy(vec![page("https://ex.test/", 200)]);
        inputs.robots_txt = Some("User-agent: *\nDisallow: /\n".to_string());
        let report = audit(&inputs);
        assert!(report
            .findings
            .iter()
            .any(|f| f.code == "ROBOTS_BLOCKS_SITE" && f.penalized));
        let ai: Vec<&Finding> = report
            .findings
            .iter()
            .filter(|f| f.code == "AI_CRAWLER_BLOCKED")
            .collect();
        assert_eq!(ai.len(), AI_CRAWLERS.len());
        assert!(ai.iter().all(|f| !f.penalized));
        assert!(report.score < 100);
    }

    #[test]
    fn ai_crawlers_allowed_by_default_are_silent() {
        let report = audit(&healthy(vec![page("https://ex.test/", 200)]));
        assert!(!report
            .findings
            .iter()
            .any(|f| f.code == "AI_CRAWLER_BLOCKED"));
    }

    #[test]
    fn named_ai_crawler_group_is_respected() {
        let mut inputs = healthy(vec![page("https://ex.test/", 200)]);
        inputs.robots_txt = Some("User-agent: GPTBot\nDisallow: /\n".to_string());
        let report = audit(&inputs);
        let blocked: Vec<&str> = report
            .findings
            .iter()
            .filter(|f| f.code == "AI_CRAWLER_BLOCKED")
            .map(|f| f.message.as_str())
            .collect();
        assert_eq!(blocked.len(), 1);
        assert!(blocked[0].contains("GPTBot"));
    }

    #[test]
    fn noindex_start_page_caps_site_score() {
        let p = with_signal(
            page("https://ex.test/", 200),
            SignalSeverity::Fail,
            "NOINDEX",
        );
        let report = audit(&healthy(vec![p]));
        assert_eq!(report.score, 20);
    }

    #[test]
    fn canonical_to_noindex_page_is_a_fail() {
        let mut a = page("https://ex.test/", 200);
        a.analysis.canonical = Some("https://ex.test/b".to_string());
        let mut b = page("https://ex.test/b", 200);
        b.analysis.robots = Some("noindex, follow".to_string());
        let report = audit(&healthy(vec![a, b]));
        let f = report
            .findings
            .iter()
            .find(|f| f.code == "CANONICAL_TO_NOINDEX")
            .expect("finding");
        assert_eq!(f.severity, SignalSeverity::Fail);
        assert_eq!(f.url.as_deref(), Some("https://ex.test/"));
    }

    #[test]
    fn duplicate_titles_flag_every_sharing_page() {
        let mut a = page("https://ex.test/", 200);
        a.analysis.title = "Same".to_string();
        let mut b = page("https://ex.test/b", 200);
        b.analysis.title = "Same".to_string();
        let report = audit(&healthy(vec![a, b]));
        let dups = report
            .findings
            .iter()
            .filter(|f| f.code == "DUPLICATE_TITLE")
            .count();
        assert_eq!(dups, 2);
    }

    #[test]
    fn sitemap_urls_nothing_links_to_are_orphans() {
        let mut inputs = healthy(vec![page("https://ex.test/", 200)]);
        inputs.sitemap = Some(vec![
            "https://ex.test/".to_string(),
            "https://ex.test/lost".to_string(),
        ]);
        let report = audit(&inputs);
        let f = report
            .findings
            .iter()
            .find(|f| f.code == "SITEMAP_ORPHANS")
            .expect("orphan finding");
        assert!(f.message.contains("https://ex.test/lost"));
    }

    #[test]
    fn linked_sitemap_url_is_not_an_orphan() {
        let mut start = page("https://ex.test/", 200);
        start.analysis.links = vec![crate::seo::Link {
            href: "https://ex.test/lost".to_string(),
            text: "lost".to_string(),
            internal: true,
        }];
        let mut inputs = healthy(vec![start]);
        inputs.sitemap = Some(vec!["https://ex.test/lost".to_string()]);
        let report = audit(&inputs);
        assert!(!report.findings.iter().any(|f| f.code == "SITEMAP_ORPHANS"));
    }

    #[test]
    fn redirect_chains_and_broken_links_are_classified() {
        let start = page("https://ex.test/", 200);
        let mut inputs = healthy(vec![start]);
        inputs.link_targets = vec![
            LinkTarget {
                url: "https://ex.test/old".to_string(),
                status: 200,
                hops: 2,
                final_url: "https://ex.test/new".to_string(),
                sources: vec!["https://ex.test/".to_string()],
            },
            LinkTarget {
                url: "https://ex.test/gone".to_string(),
                status: 404,
                hops: 0,
                final_url: "https://ex.test/gone".to_string(),
                sources: vec!["https://ex.test/".to_string()],
            },
            LinkTarget {
                url: "https://ex.test/moved".to_string(),
                status: 200,
                hops: 1,
                final_url: "https://ex.test/moved/".to_string(),
                sources: vec!["https://ex.test/".to_string()],
            },
        ];
        let report = audit(&inputs);
        assert!(report
            .findings
            .iter()
            .any(|f| f.code == "LINK_REDIRECT_CHAIN"));
        assert!(report.findings.iter().any(|f| f.code == "LINK_BROKEN"));
        let one_hop = report
            .findings
            .iter()
            .find(|f| f.code == "LINK_REDIRECTED")
            .expect("one-hop finding");
        assert!(!one_hop.penalized);
    }

    #[test]
    fn missing_robots_and_llms_are_penalised_warns() {
        let mut inputs = healthy(vec![page("https://ex.test/", 200)]);
        inputs.robots_txt = None;
        inputs.llms_txt = false;
        let report = audit(&inputs);
        assert!(report
            .findings
            .iter()
            .any(|f| f.code == "ROBOTS_MISSING" && f.penalized));
        assert!(report
            .findings
            .iter()
            .any(|f| f.code == "AI_LLMS_TXT_MISSING" && f.penalized));
    }

    #[test]
    fn js_render_reports_title_and_content_changes() {
        let static_page = SeoAnalysis {
            url: "https://ex.test/".to_string(),
            title: "Shell".to_string(),
            word_count: 10,
            ..Default::default()
        };
        let rendered = SeoAnalysis {
            url: "https://ex.test/".to_string(),
            title: "Real title".to_string(),
            word_count: 500,
            ..Default::default()
        };
        let findings = js_render_findings(&static_page, &rendered);
        assert!(findings.iter().any(|f| f.code == "JS_TITLE_CHANGED"));
        assert!(findings
            .iter()
            .any(|f| f.code == "JS_CONTENT_ONLY_RENDERED"));
    }

    #[test]
    fn js_render_identical_pages_are_silent() {
        let a = SeoAnalysis {
            url: "https://ex.test/".to_string(),
            title: "Same".to_string(),
            word_count: 300,
            ..Default::default()
        };
        assert!(js_render_findings(&a, &a.clone()).is_empty());
    }
}
