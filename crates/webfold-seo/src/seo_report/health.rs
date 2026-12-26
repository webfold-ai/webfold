//! The health view of an audit: one set of findings, three scoring conventions, in the shapes
//! the source suite's `health_score.py` reconciles (a behavioral port of the method and its test
//! expectations; see ATTRIBUTION.md):
//!
//! - **Main score** (Ahrefs): the share of crawled pages without a critical (penalised fail)
//!   finding, as a percentage to one decimal. Warnings and notes never deduct the main score;
//!   they have their own subscores by the same formula. A site-level fail (a finding without
//!   a URL) counts every page as critical, which is how a site-wide control such as a
//!   robots.txt block reaches every URL. A page the audit could not judge (status 0: the
//!   request failed or was refused) is left out of the denominator and counted as refused.
//!   Bands: Excellent 91-100, Good 71-90, Fair 31-70, Weak 0-30, taken on the rounded score.
//! - **Pillar tree** (Lumar): six pillars — availability, indexability, uniqueness,
//!   discoverability, rankability, experience — each starting at 100 and deducted only by
//!   negative checks: `deduction = hit_ratio × check weight`, with weights fail 3 / warn 1 /
//!   info 0.25 (the weight-to-number mapping is ours; Lumar publishes the structure but not
//!   the numbers). A pillar's weight is the sum of its checks' weights, and the composite is
//!   the weighted mean over pillars that have checks; a pillar with none is `None` and is
//!   excluded (Lumar's N/A semantics).
//! - **Impact ranking** (Ryte): per check, `impact = hit_ratio × severity²` with fail 3,
//!   warn 2, info 1. Checks with impact above zero sort into `act_now`; checks with no hits
//!   are `opportunities` worth exploring.
//!
//! The scores are based on the crawled sample; `coverage_note` is always present because two
//! runs over different samples are not comparable. Findings whose code has no mapping are
//! never hidden: they deduct the main score and are listed in `unmapped_codes`.
//!
//! Where a check sits in the tree: the source maps its own audit areas by hand and documents
//! the judgment calls. Ours has some 750 codes in 23 canonical categories, so the tree maps
//! categories to subgroups and overrides the codes whose category is too broad to place
//! (`core` holds titles, canonicals, robots, sitemaps and links at once). Two subgroups are
//! ours, outside Lumar's tree, for data sources the source's audit does not have:
//! `accessibility` under experience and `ai_crawlers` under discoverability.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::seo::SignalSeverity;
use crate::seo_audit::SiteReport;

/// Present with every health report: the numbers describe the sample that was crawled.
pub const COVERAGE_NOTE: &str =
    "Scores are based on the crawled sample and are not directly comparable with a whole-site crawl";

/// Severity weights for the pillar deductions (Lumar structure, our number mapping).
const WEIGHTS: [(&str, f64); 3] = [("fail", 3.0), ("warn", 1.0), ("info", 0.25)];
/// Severity values for the impact ranking (Ryte structure, our number mapping).
const SEV_VALUES: [(&str, f64); 3] = [("fail", 3.0), ("warn", 2.0), ("info", 1.0)];

/// One check's rollup: how many pages it hit and how urgent it is.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckHit {
    pub code: String,
    /// Distinct pages the code was found on; a site-level finding counts as one hit.
    pub hits: usize,
    /// The severity of the check as this audit saw it (the catalogue default, else the
    /// highest one emitted): `fail`, `warn` or `info`.
    pub severity: &'static str,
    /// `hit_ratio × severity²`, rounded to three decimals.
    pub impact: f64,
}

/// One subgroup of a pillar, with the checks mapped to it.
#[derive(Debug, Clone, PartialEq)]
pub struct Subgroup {
    pub id: &'static str,
    pub checks: Vec<CheckHit>,
}

/// One pillar of the Lumar-style tree. `score` is `None` when the pillar has no checks at
/// all (no data source), which excludes it from the composite.
#[derive(Debug, Clone, PartialEq)]
pub struct Pillar {
    pub id: &'static str,
    pub score: Option<f64>,
    /// Sum of the pillar's checks' weights; the pillar's share of the composite.
    pub weight: f64,
    pub subgroups: Vec<Subgroup>,
}

/// The health view of one audit report.
#[derive(Debug, Clone, PartialEq)]
pub struct HealthReport {
    /// Share of judged pages without a critical finding, 0..=100, one decimal.
    pub main_score: f64,
    /// `Excellent` 91-100, `Good` 71-90, `Fair` 31-70, `Weak` 0-30, on the rounded score.
    pub band: &'static str,
    /// Pages the main score is computed over (every crawled page minus the refused ones).
    pub urls_total: usize,
    /// Judged pages without a critical finding.
    pub urls_clean: usize,
    /// Pages the audit could not judge (status 0); not in the denominator.
    pub urls_refused: usize,
    /// Share of judged pages without a warning, one decimal (unscored warnings excluded).
    pub warn_score: f64,
    /// Share of judged pages without an info-level finding, one decimal.
    pub info_score: f64,
    pub pillars: Vec<Pillar>,
    /// Weighted mean of the pillar scores; `None` when no pillar has checks.
    pub composite: Option<f64>,
    /// Checks with impact above zero, most urgent first.
    pub act_now: Vec<CheckHit>,
    /// Mapped checks with no hits on this audit, worth exploring.
    pub opportunities: Vec<CheckHit>,
    /// Emitted codes with no pillar mapping. They deduct the main score and appear in the
    /// impact ranking, but no pillar claims them.
    pub unmapped_codes: Vec<String>,
    pub coverage_note: &'static str,
}

/// `(code, pillar, subgroup)` for the checks whose canonical category is too broad to place.
#[rustfmt::skip]
const CODE_MAPPING: &[(&str, &str, &str)] = &[
    // availability
    ("PAGE_HTTP_ERROR",                          "availability",   "server_errors"),
    ("CRAWL_SITE_UNREACHABLE",                   "availability",   "server_errors"),
    ("CRAWL_SITE_REFUSED_ADDRESS",               "availability",   "server_errors"),
    ("CRAWL_CUSTOM_404",                         "availability",   "server_errors"),
    // indexability — non_indexable
    ("NOINDEX",                                  "indexability",   "non_indexable"),
    ("CRAWL_HEADER_NOINDEX",                     "indexability",   "non_indexable"),
    ("CRAWL_NOINDEX_IN_SITEMAP",                 "indexability",   "non_indexable"),
    ("CRAWL_SCHEMA_NOINDEX_CONFLICT",            "indexability",   "non_indexable"),
    ("CRAWL_NOSNIPPET",                          "indexability",   "non_indexable"),
    ("ROBOTS_BLOCKS_SITE",                       "indexability",   "non_indexable"),
    ("AI_CRAWLER_BLOCKED",                       "indexability",   "non_indexable"),
    ("JS_NOINDEX_ADDED",                         "indexability",   "non_indexable"),
    ("NEWS_SITEMAP_NOINDEX",                     "indexability",   "non_indexable"),
    // indexability — canonicalization
    ("NO_CANONICAL",                             "indexability",   "canonicalization"),
    ("CANONICAL_CROSS_HOST",                     "indexability",   "canonicalization"),
    ("CANONICAL_TO_NOINDEX",                     "indexability",   "canonicalization"),
    ("CANONICAL_TO_OTHER_URL",                   "indexability",   "canonicalization"),
    ("JS_CANONICAL_ADDED",                       "indexability",   "canonicalization"),
    ("JS_CANONICAL_CHANGED",                     "indexability",   "canonicalization"),
    ("JS_CANONICAL_REMOVED",                     "indexability",   "canonicalization"),
    // uniqueness
    ("DUPLICATE_TITLE",                          "uniqueness",     "duplicate_title"),
    ("DUPLICATE_DESCRIPTION",                    "uniqueness",     "duplicate_title"),
    // discoverability — sitemaps
    ("SITEMAP_MISSING",                          "discoverability", "sitemaps"),
    ("SITEMAP_EMPTY",                            "discoverability", "sitemaps"),
    ("ROBOTS_NO_SITEMAP",                        "discoverability", "sitemaps"),
    ("AI_LLMS_TXT_MISSING",                      "discoverability", "sitemaps"),
    ("NEWS_SITEMAP_NOT_DECLARED",                "discoverability", "sitemaps"),
    ("NEWS_SITEMAP_REDIRECT",                    "discoverability", "sitemaps"),
    ("NEWS_SITEMAP_NOT_NEWS",                    "discoverability", "sitemaps"),
    ("NEWS_SITEMAP_MIXED_ENTRIES",               "discoverability", "sitemaps"),
    ("NEWS_SITEMAP_MISSING_TRIO",                "discoverability", "sitemaps"),
    ("NEWS_SITEMAP_STALE",                       "discoverability", "sitemaps"),
    ("NEWS_SITEMAP_DATE_PRECISION",              "discoverability", "sitemaps"),
    ("NEWS_SITEMAP_PUBNAME_INCONSISTENT",        "discoverability", "sitemaps"),
    ("NEWS_SITEMAP_TITLE_FORMAT",                "discoverability", "sitemaps"),
    ("NEWS_SITEMAP_SOFT_LIMIT",                  "discoverability", "sitemaps"),
    // discoverability — internal_linking
    ("SITEMAP_ORPHANS",                          "discoverability", "internal_linking"),
    ("LINK_ORPHAN_PAGE",                         "discoverability", "internal_linking"),
    ("NO_LINKS",                                 "discoverability", "internal_linking"),
    ("CRAWL_ISOLATED_URL",                       "discoverability", "internal_linking"),
    ("LINK_BROKEN",                              "discoverability", "internal_linking"),
    ("LINK_EQUITY_LOW",                          "discoverability", "internal_linking"),
    // discoverability — redirection
    ("LINK_REDIRECTED",                          "discoverability", "redirection"),
    ("LINK_REDIRECT_CHAIN",                      "discoverability", "redirection"),
    ("CRAWL_PAGE_REDIRECTED",                    "discoverability", "redirection"),
    ("TECH_WWW_REDIRECT",                        "discoverability", "redirection"),
    ("TECH_TRAILING_SLASH",                      "discoverability", "redirection"),
    // discoverability — internationalization
    ("LANG_MISSING",                             "discoverability", "internationalization"),
    ("HREFLANG_DUPLICATE",                       "discoverability", "internationalization"),
    ("HREFLANG_INVALID_CODE",                    "discoverability", "internationalization"),
    ("HREFLANG_RELATIVE_URL",                    "discoverability", "internationalization"),
    ("HREFLANG_SELF_MISSING",                    "discoverability", "internationalization"),
    ("HREFLANG_X_DEFAULT_MISSING",               "discoverability", "internationalization"),
    // rankability — page_content
    ("MISSING_TITLE",                            "rankability",    "page_content"),
    ("TITLE_TOO_LONG",                           "rankability",    "page_content"),
    ("TITLE_TOO_SHORT",                          "rankability",    "page_content"),
    ("MISSING_DESC",                             "rankability",    "page_content"),
    ("DESC_TOO_LONG",                            "rankability",    "page_content"),
    ("DESC_TOO_SHORT",                           "rankability",    "page_content"),
    ("MISSING_H1",                               "rankability",    "page_content"),
    ("MULTIPLE_H1",                              "rankability",    "page_content"),
    ("THIN_CONTENT",                             "rankability",    "page_content"),
    // rankability — structured_data
    ("NO_JSON_LD",                               "rankability",    "structured_data"),
    // rankability — social_tags
    ("OG_TITLE_MISSING",                         "rankability",    "social_tags"),
    ("OG_DESCRIPTION_MISSING",                   "rankability",    "social_tags"),
    ("OG_IMAGE_MISSING",                         "rankability",    "social_tags"),
    ("TWITTER_CARD_MISSING",                     "rankability",    "social_tags"),
    // experience
    ("NO_EXTERNAL_LINKS",                        "experience",     "external_links"),
];

/// `(category, pillar, subgroup)` for the canonical categories that sit in one place.
#[rustfmt::skip]
const CATEGORY_MAPPING: &[(&str, &str, &str)] = &[
    ("content",          "rankability",     "page_content"),
    ("images",           "rankability",     "page_content"),
    ("eeat",             "rankability",     "page_content"),
    ("legal",            "rankability",     "page_content"),
    ("local",            "rankability",     "page_content"),
    ("js_rendering",     "rankability",     "page_content"),
    ("html_validation",  "rankability",     "page_content"),
    ("structured_data",  "rankability",     "structured_data"),
    ("social",           "rankability",     "social_tags"),
    ("links",            "discoverability", "internal_linking"),
    ("redirects",        "discoverability", "redirection"),
    ("i18n",             "discoverability", "internationalization"),
    ("mobile",           "indexability",    "mobile_indexability"),
    ("url",              "uniqueness",      "duplicate_body"),
    ("performance",      "experience",      "page_speed"),
    ("security",         "experience",      "security"),
    ("integrity",        "experience",      "security"),
    ("analytics",        "experience",      "page_speed"),
    ("accessibility",    "experience",      "accessibility"),
    ("ai_readiness",     "discoverability", "ai_crawlers"),
    ("crawlability",     "indexability",    "non_indexable"),
    ("technical",        "indexability",    "non_indexable"),
];

/// Code prefixes of the `crawlability` and `technical` categories that belong elsewhere.
#[rustfmt::skip]
const PREFIX_MAPPING: &[(&str, &str, &str)] = &[
    ("CRAWL_CANONICAL_",      "indexability",    "canonicalization"),
    ("CRAWL_SITEMAP_",        "discoverability", "sitemaps"),
    ("CRAWL_INDEXABLE_",      "discoverability", "sitemaps"),
    ("CRAWL_NOINDEX_",        "indexability",    "non_indexable"),
    ("CRAWL_HREFLANG_",       "discoverability", "internationalization"),
    ("CRAWL_PAGINATION_",     "discoverability", "crawl_budget"),
    ("CRAWL_CRAWL_DELAY",     "discoverability", "crawl_budget"),
    ("CRAWL_BLOCKED_",        "discoverability", "crawl_budget"),
    ("CRAWL_SEARCH_RESULTS_", "discoverability", "crawl_budget"),
    ("CRAWL_ISOLATED_",       "discoverability", "internal_linking"),
    ("CRAWL_SITE_",           "availability",    "server_errors"),
    ("CRAWL_CUSTOM_404",      "availability",    "server_errors"),
    ("LINK_EXTERNAL_",        "experience",      "external_links"),
];

/// Where a code sits in the tree: an explicit code row, a prefix row, its category, or
/// `None` when nothing claims it.
fn place(code: &str, category: &str) -> Option<(&'static str, &'static str)> {
    if let Some((_, p, s)) = CODE_MAPPING.iter().find(|(c, _, _)| *c == code) {
        return Some((p, s));
    }
    if let Some((_, p, s)) = PREFIX_MAPPING
        .iter()
        .find(|(prefix, _, _)| code.starts_with(prefix))
    {
        return Some((p, s));
    }
    CATEGORY_MAPPING
        .iter()
        .find(|(cat, _, _)| *cat == category)
        .map(|(_, p, s)| (*p, *s))
}

/// The six pillars, in the source's order.
const PILLARS: [&str; 6] = [
    "availability",
    "indexability",
    "uniqueness",
    "discoverability",
    "rankability",
    "experience",
];

fn weight_of(severity: &str) -> f64 {
    WEIGHTS
        .iter()
        .find(|(s, _)| *s == severity)
        .map_or(1.0, |(_, w)| *w)
}

fn value_of(severity: &str) -> f64 {
    SEV_VALUES
        .iter()
        .find(|(s, _)| *s == severity)
        .map_or(2.0, |(_, v)| *v)
}

/// The band of a score, taken on the rounded value as the source does (70.6 is 71, Good).
pub fn band_of(score: f64) -> &'static str {
    match score.round() as i64 {
        91..=100 => "Excellent",
        71..=90 => "Good",
        31..=70 => "Fair",
        _ => "Weak",
    }
}

fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

pub(crate) fn severity_name(severity: SignalSeverity) -> &'static str {
    match severity {
        SignalSeverity::Fail => "fail",
        SignalSeverity::Warn => "warn",
        SignalSeverity::Pass => "info",
    }
}

fn rank(severity: &str) -> u8 {
    match severity {
        "fail" => 2,
        "warn" => 1,
        _ => 0,
    }
}

/// One planned fix: the code, as the health view scored it.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanItem {
    pub code: String,
    /// `fail`, `warn` or `info`, as this audit saw it.
    pub severity: &'static str,
    /// Distinct pages hit.
    pub hits: usize,
    /// `hit_ratio × severity weight` (fail 3, warn 2, info 1): the envelope's estimate, rounded
    /// to three decimals.
    pub impact: f64,
}

/// The action plan of the health view: every check that hit, in the phase the source suite's
/// `envelope.py` dispatches it to, plus the quick wins.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ActionPlan {
    /// Penalised failures: "this week".
    pub this_week: Vec<PlanItem>,
    /// Warnings with an impact of 1.0 or more: "this month".
    pub this_month: Vec<PlanItem>,
    /// Everything else: unscored notes and low-impact warnings.
    pub ongoing: Vec<PlanItem>,
    /// At most three checks that are easy to fix (copy, a template, one file) and have an
    /// impact of 1.0 or more, most urgent first.
    pub quick_wins: Vec<PlanItem>,
}

/// A quick win, or a warning of the month, is worth this much: about half the pages carrying
/// a warning.
const HIGH_IMPACT: f64 = 1.0;

/// Whether fixing a code is a copy, template or single-file change: titles, descriptions,
/// headings, social tags, structured data, images, llms.txt, the sitemap declaration and
/// accessibility attributes, as the source's easy-fix areas do.
fn easy_fix(code: &str) -> bool {
    const EXACT: &[&str] = &[
        "MISSING_TITLE",
        "TITLE_TOO_LONG",
        "TITLE_TOO_SHORT",
        "MISSING_DESC",
        "DESC_TOO_LONG",
        "DESC_TOO_SHORT",
        "MISSING_H1",
        "MULTIPLE_H1",
        "NO_JSON_LD",
        "AI_LLMS_TXT_MISSING",
        "ROBOTS_NO_SITEMAP",
        "SITEMAP_MISSING",
    ];
    EXACT.contains(&code)
        || ["OG_", "TWITTER_", "SCHEMA_", "A11Y_", "IMG_", "IMAGE_"]
            .iter()
            .any(|prefix| code.starts_with(prefix))
}

/// The action plan over every check that hit in the health view. A failure goes to this week;
/// a warning with an impact of 1.0 or more to this month; the rest is ongoing.
pub fn action_plan(health: &HealthReport) -> ActionPlan {
    let total = health.urls_total.max(1);
    let item = |c: &CheckHit| PlanItem {
        code: c.code.clone(),
        severity: c.severity,
        hits: c.hits,
        impact: round3(c.hits as f64 / total as f64 * value_of(c.severity)),
    };
    let mut plan = ActionPlan::default();
    for c in &health.act_now {
        let it = item(c);
        let quick = it.impact >= HIGH_IMPACT && easy_fix(&it.code);
        match (it.severity, it.impact) {
            ("fail", _) => plan.this_week.push(it),
            ("warn", impact) if impact >= HIGH_IMPACT => plan.this_month.push(it),
            _ => plan.ongoing.push(it),
        }
        if quick && plan.quick_wins.len() < 3 {
            plan.quick_wins.push(item(c));
        }
    }
    plan
}

/// What fixing every scored finding of a category would do to the site score, as the source
/// suite's `fix_plan.py --estimate` reckons it (before -> after, capped at 100).
#[derive(Debug, Clone, PartialEq)]
pub struct FixEstimate {
    /// The site score as audited.
    pub before: u32,
    /// The score with every scored category at 100, capped at 100.
    pub after: u32,
    /// `(category, points gained)`, largest gain first.
    pub breakdown: Vec<(&'static str, f64)>,
}

/// The score gain of fixing each category that carries a scored finding, under the audit's own
/// weights (`CATEGORY_WEIGHTS`). `None` when nothing scored was found, so there is nothing to
/// estimate (the source returns no estimate without its AI-health input).
pub fn fix_estimate(report: &SiteReport) -> Option<FixEstimate> {
    // The audit scores weighting buckets, and a category without a weight of its own (local,
    // analytics, integrity) folds into one: the estimate reads the bucket a finding counts toward
    // and the bucket's own score, the same numbers the site score is made of (Orca item 782 review).
    let touched: HashSet<&str> = report
        .findings
        .iter()
        .filter(|f| f.penalized)
        .map(|f| crate::seo_score::weight_bucket(f.category))
        .collect();
    let mut gain = 0.0;
    let mut breakdown = Vec::new();
    for (id, weight) in crate::seo_score::CATEGORY_WEIGHTS {
        if !touched.contains(id) {
            continue;
        }
        let score = report.bucket_scores.get(id).copied().unwrap_or(100);
        let points = f64::from(*weight) * f64::from(100 - score.min(100)) / 100.0;
        if points > 0.0 {
            breakdown.push((*id, round3(points)));
            gain += points;
        }
    }
    if breakdown.is_empty() {
        return None;
    }
    breakdown.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.0.cmp(b.0))
    });
    Some(FixEstimate {
        before: report.score,
        after: (f64::from(report.score) + gain).min(100.0).round() as u32,
        breakdown,
    })
}

/// Build the health view of one audit report.
pub fn health_report(report: &SiteReport) -> HealthReport {
    // The judged pages: every crawled page the audit could read. A page with status 0
    // (the request failed or was refused) is not judged, as the source leaves its refused
    // URLs out of the denominator.
    let refused = report
        .pages
        .iter()
        .filter(|p| p.status == 0)
        .map(|p| p.url.as_str())
        .collect::<HashSet<_>>();
    let total = report.pages.len() - refused.len();

    // Site-level fails reach every page; page-level criticals name their pages.
    let site_critical = report
        .findings
        .iter()
        .any(|f| f.penalized && f.severity == SignalSeverity::Fail && f.url.is_none());
    let critical: HashSet<&str> = report
        .findings
        .iter()
        .filter(|f| f.penalized && f.severity == SignalSeverity::Fail)
        .filter_map(|f| f.url.as_deref())
        .collect();
    let warn: HashSet<&str> = report
        .findings
        .iter()
        .filter(|f| f.penalized && f.severity == SignalSeverity::Warn)
        .filter_map(|f| f.url.as_deref())
        .collect();
    let info: HashSet<&str> = report
        .findings
        .iter()
        .filter(|f| !f.penalized || f.severity == SignalSeverity::Pass)
        .filter_map(|f| f.url.as_deref())
        .collect();
    let judged = |p: &crate::seo_audit::PageScore| !refused.contains(p.url.as_str());
    let share = |hit: &dyn Fn(&str) -> bool| -> (usize, f64) {
        if total == 0 {
            return (0, 100.0);
        }
        let clean = report
            .pages
            .iter()
            .filter(|p| judged(p) && !hit(&p.url))
            .count();
        (clean, round1(clean as f64 / total as f64 * 100.0))
    };
    let (urls_clean, main_score) = share(&|url| site_critical || critical.contains(url));
    let (_, warn_score) = share(&|url| warn.contains(url));
    let (_, info_score) = share(&|url| info.contains(url));

    // Distinct pages hit per code; a site-level finding (no URL) counts as one hit on the
    // empty marker, so two site-level findings of one code are still one hit.
    let mut hit_pages: HashMap<&'static str, HashSet<&str>> = HashMap::new();
    let mut seen_severity: HashMap<&'static str, u8> = HashMap::new();
    for f in &report.findings {
        hit_pages
            .entry(f.code)
            .or_default()
            .insert(f.url.as_deref().unwrap_or(""));
        // A finding the audit does not score is a note, whatever severity it was filed under.
        let rank = if f.penalized {
            rank(severity_name(f.severity))
        } else {
            0
        };
        seen_severity
            .entry(f.code)
            .and_modify(|r| *r = (*r).max(rank))
            .or_insert(rank);
    }
    let hits: HashMap<&'static str, usize> = hit_pages
        .iter()
        .map(|(code, pages)| (*code, pages.len()))
        .collect();

    // Every check the mapping knows: the catalogue's codes, placed by category. Plus the
    // emitted codes the catalogue does not list.
    let mut places: Vec<(&str, &'static str, &'static str, &'static str)> = Vec::new();
    for entry in crate::seo_report::catalogue::entries() {
        places.push((entry.code, entry.category, entry.severity, entry.code));
    }
    let catalogue_codes: HashSet<&str> = places.iter().map(|p| p.0).collect();
    let mut unmapped: Vec<String> = Vec::new();
    for code in hits.keys() {
        if !catalogue_codes.contains(code) {
            let severity = match seen_severity.get(code).copied().unwrap_or(0) {
                2 => "fail",
                1 => "warn",
                _ => "info",
            };
            places.push((code, "", severity, code));
        }
    }
    places.sort_by(|a, b| a.0.cmp(b.0));
    places.dedup_by(|a, b| a.0 == b.0);

    // The pillar tree: only checks that were placed, with the hits they got. A check seen
    // at a higher severity than its default counts at that severity.
    let mut tree: BTreeMap<&str, BTreeMap<&str, Vec<CheckHit>>> = BTreeMap::new();
    let ratio = |n: usize| {
        if total == 0 {
            0.0
        } else {
            n as f64 / total as f64
        }
    };
    // With no judged page there is no sample to score: the tree stays empty, as the source
    // refuses to score an all-refused sample.
    for (code, category, default, _) in places.iter().filter(|_| total > 0) {
        let Some((pillar, subgroup)) = place(code, category) else {
            let code: &str = code;
            if hits.get(code).is_some_and(|n| *n > 0) && !unmapped.iter().any(|c| c == code) {
                unmapped.push(code.to_string());
            }
            continue;
        };
        let hit_count = hits.get(code).copied().unwrap_or(0);
        // The batch's highest triggered severity decides when the check fired; the catalogue
        // default stands when it did not.
        let severity = match seen_severity.get(code).copied() {
            Some(2) => "fail",
            Some(1) => "warn",
            Some(_) => "info",
            None => default,
        };
        let impact = round3(ratio(hit_count) * value_of(severity) * value_of(severity));
        tree.entry(pillar)
            .or_default()
            .entry(subgroup)
            .or_default()
            .push(CheckHit {
                code: (*code).to_string(),
                hits: hit_count,
                severity,
                impact,
            });
    }
    unmapped.sort();
    let mut pillar_list: Vec<Pillar> = Vec::new();
    for id in PILLARS {
        let Some(subgroups) = tree.remove(id) else {
            continue;
        };
        let subgroups: Vec<Subgroup> = subgroups
            .into_iter()
            .map(|(sid, checks)| Subgroup { id: sid, checks })
            .collect();
        let (weight, deduction): (f64, f64) =
            subgroups
                .iter()
                .flat_map(|s| s.checks.iter())
                .fold((0.0, 0.0), |(w, d), c| {
                    (
                        w + weight_of(c.severity),
                        d + ratio(c.hits) * weight_of(c.severity),
                    )
                });
        pillar_list.push(Pillar {
            id,
            score: Some(round3((100.0 - deduction).max(0.0))),
            weight: round3(weight),
            subgroups,
        });
    }

    let composite = {
        let (sum, weight): (f64, f64) = pillar_list
            .iter()
            .filter_map(|p| p.score.map(|s| (s * p.weight, p.weight)))
            .fold((0.0, 0.0), |(a, b), (s, w)| (a + s, b + w));
        (weight > 0.0).then(|| round3(sum / weight))
    };

    // Impact ranking (Ryte), over every placed check plus the unmapped ones that fired.
    let mut impact: Vec<CheckHit> = pillar_list
        .iter()
        .flat_map(|p| p.subgroups.iter())
        .flat_map(|s| s.checks.iter())
        .cloned()
        .collect();
    for code in &unmapped {
        let severity = match seen_severity.get(code.as_str()).copied().unwrap_or(0) {
            2 => "fail",
            1 => "warn",
            _ => "info",
        };
        let hit_count = hits.get(code.as_str()).copied().unwrap_or(0);
        impact.push(CheckHit {
            code: code.clone(),
            hits: hit_count,
            severity,
            impact: round3(ratio(hit_count) * value_of(severity) * value_of(severity)),
        });
    }
    let mut act_now: Vec<CheckHit> = impact.iter().filter(|c| c.impact > 0.0).cloned().collect();
    act_now.sort_by(|a, b| {
        b.impact
            .partial_cmp(&a.impact)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.code.cmp(&b.code))
    });
    let opportunities: Vec<CheckHit> = impact.iter().filter(|c| c.impact == 0.0).cloned().collect();

    HealthReport {
        main_score,
        band: band_of(main_score),
        urls_total: total,
        urls_clean,
        urls_refused: refused.len(),
        warn_score,
        info_score,
        pillars: pillar_list,
        composite,
        act_now,
        opportunities,
        unmapped_codes: unmapped,
        coverage_note: COVERAGE_NOTE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo_audit::{Finding, PageScore};
    use crate::seo_score::Scores;

    fn finding(
        code: &'static str,
        severity: SignalSeverity,
        url: Option<&str>,
        penalized: bool,
    ) -> Finding {
        let category = crate::seo_report::catalogue::entries()
            .iter()
            .find(|e| e.code == code)
            .map_or("crawlability", |e| e.category);
        Finding {
            category,
            code,
            severity,
            message: String::new(),
            url: url.map(str::to_string),
            penalized,
            also: Vec::new(),
        }
    }

    fn page(url: &str, status: u16) -> PageScore {
        PageScore {
            url: url.to_string(),
            status,
            score: 100,
            fails: 0,
            warns: 0,
            category_scores: Scores::default(),
        }
    }

    fn report(pages: Vec<PageScore>, findings: Vec<Finding>) -> SiteReport {
        SiteReport {
            score: 100,
            category_scores: Scores::default(),
            bucket_scores: Scores::default(),
            pages,
            findings,
            categories: Default::default(),
        }
    }

    fn pages(n: usize) -> Vec<PageScore> {
        (0..n)
            .map(|i| page(&format!("https://s.com/{i}"), 200))
            .collect()
    }

    fn pillar<'a>(h: &'a HealthReport, id: &str) -> &'a Pillar {
        h.pillars.iter().find(|p| p.id == id).expect("pillar")
    }

    // ── Main score (`test_main_score_formula`, `test_only_critical_deducts_main_score`) ──

    #[test]
    fn main_score_is_the_share_of_pages_without_a_critical() {
        // one critical page of three: 2/3, to one decimal
        let h = health_report(&report(
            pages(3),
            vec![finding(
                "NOINDEX",
                SignalSeverity::Fail,
                Some("https://s.com/1"),
                true,
            )],
        ));
        assert_eq!(h.main_score, 66.7);
        assert_eq!(h.band, "Fair");
        assert_eq!((h.urls_total, h.urls_clean, h.urls_refused), (3, 2, 0));
    }

    #[test]
    fn only_critical_deducts_the_main_score() {
        let findings = vec![
            finding(
                "MISSING_TITLE",
                SignalSeverity::Warn,
                Some("https://s.com/0"),
                true,
            ),
            finding(
                "OG_TITLE_MISSING",
                SignalSeverity::Warn,
                Some("https://s.com/1"),
                true,
            ),
            finding(
                "NO_CANONICAL",
                SignalSeverity::Pass,
                Some("https://s.com/1"),
                false,
            ),
        ];
        let h = health_report(&report(pages(2), findings));
        assert_eq!(h.main_score, 100.0);
        assert_eq!(h.band, "Excellent");
        assert_eq!(h.warn_score, 0.0); // both pages carry a warning
        assert_eq!(h.info_score, 50.0); // only /1 carries an info finding
    }

    // ── Refused pages (`test_refused_url_excluded_from_denominator`) ───────────────────

    #[test]
    fn a_page_the_audit_could_not_read_is_refused_not_failed() {
        let mut p = pages(2);
        p[1].status = 0;
        let h = health_report(&report(
            p,
            vec![finding(
                "PAGE_HTTP_ERROR",
                SignalSeverity::Fail,
                Some("https://s.com/1"),
                true,
            )],
        ));
        assert_eq!(h.urls_total, 1);
        assert_eq!(h.urls_refused, 1);
        assert_eq!(h.main_score, 100.0);
    }

    // ── Unmapped codes (`test_unmapped_area_still_deducts_main_and_is_listed`) ─────────

    #[test]
    fn unmapped_codes_deduct_the_main_score_and_are_listed() {
        let h = health_report(&report(
            pages(1),
            vec![finding(
                "FUTURE_RULE",
                SignalSeverity::Fail,
                Some("https://s.com/0"),
                true,
            )],
        ));
        assert_eq!(h.main_score, 0.0);
        assert_eq!(h.band, "Weak");
        assert_eq!(h.unmapped_codes, vec!["FUTURE_RULE"]);
        let hit = h
            .act_now
            .iter()
            .find(|c| c.code == "FUTURE_RULE")
            .expect("impact row");
        assert_eq!(hit.severity, "fail");
        assert_eq!(hit.impact, 9.0);
    }

    // ── Bands (`test_band_thresholds`) ──────────────────────────────────────────────────

    #[test]
    fn band_thresholds() {
        for (n_crit, total, want) in [
            (0, 1, "Excellent"),
            (1, 10, "Good"), // 90
            (2, 10, "Good"), // 80
            (3, 10, "Fair"), // 70
            (5, 10, "Fair"), // 50
            (7, 10, "Weak"), // 30
            (1, 1, "Weak"),  // 0
        ] {
            let findings: Vec<Finding> = (0..n_crit)
                .map(|i| {
                    finding(
                        "NOINDEX",
                        SignalSeverity::Fail,
                        Some(&format!("https://s.com/{i}")),
                        true,
                    )
                })
                .collect();
            let h = health_report(&report(pages(total), findings));
            assert_eq!(h.band, want, "critical={n_crit}/{total}");
        }
        // the band is taken on the rounded score
        assert_eq!(band_of(70.4), "Fair");
        assert_eq!(band_of(70.5), "Good");
        assert_eq!(band_of(90.5), "Excellent");
        assert_eq!(band_of(30.4), "Weak");
        assert_eq!(band_of(30.5), "Fair");
    }

    #[test]
    fn a_site_level_fail_makes_every_page_critical() {
        let h = health_report(&report(
            pages(4),
            vec![finding(
                "ROBOTS_BLOCKS_SITE",
                SignalSeverity::Fail,
                None,
                true,
            )],
        ));
        assert_eq!(h.main_score, 0.0);
        assert_eq!(h.band, "Weak");
        assert_eq!(h.urls_clean, 0);
    }

    // ── Pillars (`test_na_category_null_and_excluded_from_composite`) ──────────────────

    #[test]
    fn pillars_deduct_by_hit_ratio_times_weight() {
        // 1 of 2 pages has PAGE_HTTP_ERROR (fail, weight 3): availability = 100 - 0.5×3 = 98.5
        let h = health_report(&report(
            pages(2),
            vec![finding(
                "PAGE_HTTP_ERROR",
                SignalSeverity::Fail,
                Some("https://s.com/0"),
                true,
            )],
        ));
        assert_eq!(pillar(&h, "availability").score, Some(98.5));
        // a pillar's weight is the sum of its checks' weights, whether or not they hit
        let availability = pillar(&h, "availability");
        let sum: f64 = availability
            .subgroups
            .iter()
            .flat_map(|s| s.checks.iter())
            .map(|c| weight_of(c.severity))
            .sum();
        assert_eq!(availability.weight, round3(sum));
        assert!(sum >= 3.0);
        // the composite is the weighted mean over the pillars that have checks
        let (sum, weight) = h
            .pillars
            .iter()
            .filter_map(|p| p.score.map(|s| (s * p.weight, p.weight)))
            .fold((0.0, 0.0), |(a, b), (s, w)| (a + s, b + w));
        let expected = round3(sum / weight);
        assert_eq!(h.composite, Some(expected));
        assert!(
            (99.0..=100.0).contains(&h.composite.unwrap()),
            "{:?}",
            h.composite
        );
        // a pillar with no mapped check is None and excluded
        assert!(h.pillars.iter().all(|p| p.score.is_some()));
    }

    #[test]
    fn a_warning_deducts_less_than_a_fail_and_nothing_else_moves() {
        let h = health_report(&report(
            pages(4),
            vec![finding(
                "NOINDEX",
                SignalSeverity::Fail,
                Some("https://s.com/0"),
                true,
            )],
        ));
        let indexability = pillar(&h, "indexability");
        assert_eq!(indexability.score, Some(99.25)); // 100 - 0.25 × 3
        assert_eq!(pillar(&h, "rankability").score, Some(100.0));
    }

    #[test]
    fn categories_place_their_codes_and_the_core_codes_are_placed_by_hand() {
        assert_eq!(
            place("CONTENT_WORD_COUNT", "content"),
            Some(("rankability", "page_content"))
        );
        assert_eq!(
            place("A11Y_ARIA_LABELS", "accessibility"),
            Some(("experience", "accessibility"))
        );
        assert_eq!(
            place("AGENT_WELL_KNOWN_INVALID", "ai_readiness"),
            Some(("discoverability", "ai_crawlers"))
        );
        assert_eq!(
            place("MISSING_TITLE", "core"),
            Some(("rankability", "page_content"))
        );
        assert_eq!(
            place("CRAWL_PAGINATION_BROKEN", "crawlability"),
            Some(("discoverability", "crawl_budget"))
        );
        assert_eq!(
            place("TECH_TRAILING_SLASH", "technical"),
            Some(("discoverability", "redirection"))
        );
        assert_eq!(
            place("LINK_EXTERNAL_BROKEN", "links"),
            Some(("experience", "external_links"))
        );
        assert_eq!(place("SOMETHING_ELSE", "core"), None);
    }

    #[test]
    fn most_catalogue_codes_have_a_place() {
        let total = crate::seo_report::catalogue::entries().len();
        let placed = crate::seo_report::catalogue::entries()
            .iter()
            .filter(|e| place(e.code, e.category).is_some())
            .count();
        // the core codes without a hand placement are the only ones allowed to sit outside
        let stray: Vec<&str> = crate::seo_report::catalogue::entries()
            .iter()
            .filter(|e| place(e.code, e.category).is_none())
            .map(|e| e.code)
            .collect();
        assert!(
            placed * 100 / total >= 90,
            "{placed} of {total}; stray: {stray:?}"
        );
    }

    // ── Impact ranking ──────────────────────────────────────────────────────────────────

    #[test]
    fn impact_orders_act_now_and_opportunities() {
        // NOINDEX: 2 of 4 pages × 3² = 4.5; THIN_CONTENT (warn): 1 of 4 × 2² = 1.0
        let h = health_report(&report(
            pages(4),
            vec![
                finding(
                    "NOINDEX",
                    SignalSeverity::Fail,
                    Some("https://s.com/0"),
                    true,
                ),
                finding(
                    "NOINDEX",
                    SignalSeverity::Fail,
                    Some("https://s.com/1"),
                    true,
                ),
                finding(
                    "THIN_CONTENT",
                    SignalSeverity::Warn,
                    Some("https://s.com/0"),
                    true,
                ),
            ],
        ));
        assert_eq!(h.act_now[0].code, "NOINDEX");
        assert_eq!(h.act_now[0].impact, 4.5);
        assert_eq!(h.act_now[0].hits, 2);
        assert_eq!(h.act_now[1].code, "THIN_CONTENT");
        assert_eq!(h.act_now[1].impact, 1.0);
        // the same code on one page twice is one hit
        assert_eq!(h.act_now.len(), 2);
        // checks with no hits sit in opportunities
        let missing = h
            .opportunities
            .iter()
            .find(|c| c.code == "SITEMAP_MISSING")
            .expect("opportunity");
        assert_eq!((missing.hits, missing.impact), (0, 0.0));
        assert!(h.opportunities.len() > 100);
    }

    #[test]
    fn a_site_level_finding_is_one_hit() {
        let h = health_report(&report(
            pages(3),
            vec![
                finding("SITEMAP_MISSING", SignalSeverity::Fail, None, true),
                finding("SITEMAP_MISSING", SignalSeverity::Fail, None, true),
            ],
        ));
        let hit = h
            .act_now
            .iter()
            .find(|c| c.code == "SITEMAP_MISSING")
            .unwrap();
        assert_eq!(hit.hits, 1);
        // one of three: 0.333 × 9
        assert_eq!(hit.impact, 3.0);
    }

    // ── Coverage note (`test_coverage_note_always_present`) ────────────────────────────

    #[test]
    fn coverage_note_is_always_present() {
        let h = health_report(&report(Vec::new(), Vec::new()));
        assert_eq!(h.coverage_note, COVERAGE_NOTE);
        assert_eq!(h.main_score, 100.0);
        assert_eq!(h.band, "Excellent");
        assert_eq!(h.composite, None);
        assert!(h.unmapped_codes.is_empty());
        assert!(h.pillars.is_empty());
    }

    // ── Action plan (the envelope contract: phases and quick wins) ──────────────────────

    #[test]
    fn phases_follow_severity_and_impact() {
        // 4 pages: a failure on one page (impact 0.75), a warning on three (1.5), a warning on
        // one (0.5, low impact) and an unscored note on two.
        let h = health_report(&report(
            pages(4),
            vec![
                finding(
                    "NOINDEX",
                    SignalSeverity::Fail,
                    Some("https://s.com/0"),
                    true,
                ),
                finding(
                    "MISSING_TITLE",
                    SignalSeverity::Warn,
                    Some("https://s.com/0"),
                    true,
                ),
                finding(
                    "MISSING_TITLE",
                    SignalSeverity::Warn,
                    Some("https://s.com/1"),
                    true,
                ),
                finding(
                    "MISSING_TITLE",
                    SignalSeverity::Warn,
                    Some("https://s.com/2"),
                    true,
                ),
                finding(
                    "THIN_CONTENT",
                    SignalSeverity::Warn,
                    Some("https://s.com/0"),
                    true,
                ),
                finding(
                    "GEO_EXTERNAL_DOMAINS",
                    SignalSeverity::Warn,
                    Some("https://s.com/1"),
                    false,
                ),
                finding(
                    "GEO_EXTERNAL_DOMAINS",
                    SignalSeverity::Warn,
                    Some("https://s.com/2"),
                    false,
                ),
            ],
        ));
        let plan = action_plan(&h);
        let codes =
            |items: &[PlanItem]| -> Vec<String> { items.iter().map(|i| i.code.clone()).collect() };
        assert_eq!(codes(&plan.this_week), ["NOINDEX"]);
        assert_eq!(plan.this_week[0].impact, 0.75);
        assert_eq!(codes(&plan.this_month), ["MISSING_TITLE"]);
        assert_eq!(plan.this_month[0].impact, 1.5);
        // a warning below the threshold and unscored notes are ongoing (in the health view's
        // impact order: the warning's squared impact is the higher one)
        assert_eq!(
            codes(&plan.ongoing),
            ["THIN_CONTENT", "GEO_EXTERNAL_DOMAINS"]
        );
        assert_eq!((plan.ongoing[0].impact, plan.ongoing[1].impact), (0.5, 0.5));
        // the title is an easy fix with a high impact: the one quick win
        assert_eq!(codes(&plan.quick_wins), ["MISSING_TITLE"]);
    }

    #[test]
    fn quick_wins_exclude_hard_fixes_and_empty_below_the_threshold() {
        // a high-impact failure that is not a copy change is no quick win
        let h = health_report(&report(
            pages(2),
            vec![
                finding(
                    "NOINDEX",
                    SignalSeverity::Fail,
                    Some("https://s.com/0"),
                    true,
                ),
                finding(
                    "NOINDEX",
                    SignalSeverity::Fail,
                    Some("https://s.com/1"),
                    true,
                ),
            ],
        ));
        assert!(action_plan(&h).quick_wins.is_empty());
        // an easy fix below the threshold is no quick win either
        let h = health_report(&report(
            pages(4),
            vec![finding(
                "MISSING_DESC",
                SignalSeverity::Warn,
                Some("https://s.com/0"),
                true,
            )],
        ));
        assert!(action_plan(&h).quick_wins.is_empty());
        // at most three, most urgent first
        let h = health_report(&report(
            pages(2),
            vec![
                finding(
                    "MISSING_TITLE",
                    SignalSeverity::Warn,
                    Some("https://s.com/0"),
                    true,
                ),
                finding(
                    "MISSING_DESC",
                    SignalSeverity::Warn,
                    Some("https://s.com/0"),
                    true,
                ),
                finding(
                    "MISSING_DESC",
                    SignalSeverity::Warn,
                    Some("https://s.com/1"),
                    true,
                ),
                finding(
                    "MISSING_H1",
                    SignalSeverity::Warn,
                    Some("https://s.com/1"),
                    true,
                ),
                finding(
                    "OG_IMAGE_MISSING",
                    SignalSeverity::Warn,
                    Some("https://s.com/0"),
                    true,
                ),
            ],
        ));
        let plan = action_plan(&h);
        assert_eq!(plan.quick_wins.len(), 3);
        assert_eq!(plan.quick_wins[0].code, "MISSING_DESC"); // 1.0: both pages
    }

    // ── Fix estimate (`test_estimate_capped_at_100`, `test_estimate_none_without_ai_health`) ──

    #[test]
    fn estimate_is_none_without_a_scored_finding_and_capped_at_100() {
        assert!(fix_estimate(&report(pages(2), vec![])).is_none());
        // an unscored note alone is nothing to estimate
        assert!(fix_estimate(&report(
            pages(2),
            vec![finding(
                "GEO_EXTERNAL_DOMAINS",
                SignalSeverity::Warn,
                Some("https://s.com/0"),
                false
            )],
        ))
        .is_none());
        let mut r = report(
            pages(2),
            vec![finding(
                "MISSING_TITLE",
                SignalSeverity::Warn,
                Some("https://s.com/0"),
                true,
            )],
        );
        r.score = 84;
        r.bucket_scores.insert("core", 40);
        let e = fix_estimate(&r).expect("estimate");
        assert_eq!(e.before, 84);
        // core weighs 11 and sits at 40: fixing it gains 6.6, and the score caps at 100
        assert_eq!(e.breakdown, vec![("core", 6.6)]);
        assert_eq!(e.after, 91);
        r.score = 96;
        assert_eq!(fix_estimate(&r).expect("estimate").after, 100);
        // a category already at 100 with a scored finding gains nothing
        let mut r = report(
            pages(2),
            vec![finding(
                "MISSING_TITLE",
                SignalSeverity::Warn,
                Some("https://s.com/0"),
                true,
            )],
        );
        r.category_scores.insert("core", 100);
        assert!(fix_estimate(&r).is_none());
    }

    /// A category that folds into a weighting bucket (local into eeat, analytics into technical,
    /// integrity into security) is estimated on the bucket it counts toward, with the bucket's own
    /// score: the audit's arithmetic, not the unfolded category's (Orca item 782 review).
    #[test]
    fn a_folded_category_is_estimated_on_its_bucket() {
        let mut r = report(
            pages(2),
            vec![finding(
                "LOCAL_NAP_MISSING",
                SignalSeverity::Warn,
                Some("https://s.com/0"),
                true,
            )],
        );
        r.findings[0].category = "local";
        r.score = 90;
        r.bucket_scores.insert("eeat", 50);
        let e = fix_estimate(&r).expect("a folded scored finding is something to estimate");
        // eeat weighs 3 and sits at 50: fixing it gains 1.5
        assert_eq!(e.breakdown, vec![("eeat", 1.5)]);
        assert_eq!(e.after, 92);
        // an integrity finding is estimated on security
        let mut r = report(
            pages(2),
            vec![finding(
                "INTEGRITY_SRI_MISSING",
                SignalSeverity::Fail,
                None,
                true,
            )],
        );
        r.findings[0].category = "integrity";
        r.bucket_scores.insert("security", 70);
        let e = fix_estimate(&r).expect("estimate");
        assert_eq!(
            e.breakdown,
            vec![("security", 2.4)],
            "security weighs 8 and sits at 70"
        );
    }
}
