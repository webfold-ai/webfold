//! Scores for the site audit: canonical categories, weights, and the score arithmetic.
//!
//! The audit runs about 500 rules, so the score is built from categories rather than from a raw
//! count of findings. Every finding carries one canonical category id (see `canonical_category`).
//! A category score starts at 100 and loses 30 per distinct penalised Fail code and 10 per
//! distinct penalised Warn code in that category, floored at 0. Instances of one code count once.
//!
//! A page's overall score is the weighted mean of its weighting buckets (`CATEGORY_WEIGHTS`). The
//! three ids that have no weight of their own fold into a bucket for weighting only: `local`
//! into `eeat`, `analytics` into `technical`, `integrity` into `security`. Their own category
//! scores are still reported.
//!
//! The site score is the weighted mean of the site bucket scores. A site bucket is the mean of
//! the page bucket scores (non-2xx pages count as 0), minus 30 per distinct penalised site-level
//! Fail code and 10 per Warn code (findings with no URL). Caps: 20 when the start page carries a
//! penalised `NOINDEX` or the site a penalised `ROBOTS_BLOCKS_SITE`; 0 when no page returned 2xx.
//!
//! Findings must already carry canonical ids. `crate::seo_audit::audit` maps them before scoring.
//! Findings with `penalized: false` never change a score.

use std::collections::{BTreeMap, BTreeSet};

use crate::seo::SignalSeverity;
use crate::seo_audit::Finding;

/// Every canonical category id a finding can carry.
pub const CATEGORY_IDS: [&str; 23] = [
    "core",
    "content",
    "links",
    "images",
    "crawlability",
    "technical",
    "redirects",
    "structured_data",
    "performance",
    "js_rendering",
    "accessibility",
    "security",
    "social",
    "eeat",
    "url",
    "mobile",
    "i18n",
    "html_validation",
    "ai_readiness",
    "legal",
    "local",
    "analytics",
    "integrity",
];

/// Weight of each weighting bucket in the overall score. Sums to 100.
pub const CATEGORY_WEIGHTS: &[(&str, u32)] = &[
    ("core", 11),
    ("performance", 10),
    ("links", 8),
    ("images", 8),
    ("security", 8),
    ("technical", 7),
    ("accessibility", 7),
    ("crawlability", 5),
    ("structured_data", 5),
    ("js_rendering", 5),
    ("content", 5),
    ("social", 3),
    ("eeat", 3),
    ("url", 3),
    ("redirects", 3),
    ("mobile", 2),
    ("i18n", 2),
    ("html_validation", 2),
    ("ai_readiness", 2),
    ("legal", 1),
];

/// Category scores by canonical id.
pub type Scores = BTreeMap<&'static str, u32>;

/// Maps any category string a finding carries to its canonical id. Case, spaces, hyphens and
/// underscores are ignored, so "Core SEO", "core-seo" and "core_seo" all give `core`.
/// Unknown strings map to `technical`.
pub fn canonical_category(raw: &str) -> &'static str {
    let key: String = raw
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    match key.as_str() {
        "core" | "coreseo" => "core",
        "content" => "content",
        "links" | "link" => "links",
        "images" | "image" => "images",
        "crawlability" => "crawlability",
        "technical" => "technical",
        "redirects" | "redirect" => "redirects",
        "structureddata" | "schema" => "structured_data",
        "performance" => "performance",
        "jsrendering" | "jsrender" => "js_rendering",
        "accessibility" | "a11y" => "accessibility",
        "security" => "security",
        "social" | "socialmedia" => "social",
        "eeat" => "eeat",
        "url" => "url",
        "mobile" => "mobile",
        "i18n" => "i18n",
        "htmlvalidation" => "html_validation",
        "aireadiness" => "ai_readiness",
        "legal" => "legal",
        "local" => "local",
        "analytics" => "analytics",
        "integrity" => "integrity",
        _ => "technical",
    }
}

/// The weighting bucket a canonical id counts toward. Ids with no weight fold into a bucket.
pub fn weight_bucket(id: &'static str) -> &'static str {
    match id {
        "local" => "eeat",
        "analytics" => "technical",
        "integrity" => "security",
        other => other,
    }
}

/// Subtracts the penalties of the distinct penalised (code, severity) pairs from `base`.
fn deduct<'a>(base: u32, findings: impl Iterator<Item = &'a Finding>) -> u32 {
    let codes: BTreeSet<(&'static str, bool)> = findings
        .filter(|f| f.penalized)
        .filter_map(|f| match f.severity {
            SignalSeverity::Fail => Some((f.code, true)),
            SignalSeverity::Warn => Some((f.code, false)),
            SignalSeverity::Pass => None,
        })
        .collect();
    codes.iter().fold(base, |score, (_, is_fail)| {
        score.saturating_sub(if *is_fail { 30 } else { 10 })
    })
}

/// Weighted mean of the bucket scores, rounded half up.
fn weighted(buckets: &Scores) -> u32 {
    let sum: u32 = CATEGORY_WEIGHTS
        .iter()
        .map(|(id, w)| w * buckets.get(id).copied().unwrap_or(0))
        .sum();
    (sum + 50) / 100
}

/// Mean of `values` (count `n`), rounded half up. Zero when `n` is zero.
fn mean(sum: u64, n: usize) -> u32 {
    if n == 0 {
        return 0;
    }
    let n = n as u64;
    ((2 * sum + n) / (2 * n)) as u32
}

/// One page's scores.
#[derive(Debug, Clone, Default)]
pub struct PageCard {
    /// Whether the page returned 2xx.
    pub ok: bool,
    /// Weighted overall score of the page.
    pub score: u32,
    /// Score of each canonical category.
    pub categories: Scores,
    /// Score of each weighting bucket, used for the overall score.
    pub buckets: Scores,
}

/// Scores one page from the findings that name its URL.
pub fn page_card(url: &str, status: u16, findings: &[Finding]) -> PageCard {
    let ok = (200..300).contains(&status);
    let own: Vec<&Finding> = findings
        .iter()
        .filter(|f| f.url.as_deref() == Some(url))
        .collect();
    let categories: Scores = CATEGORY_IDS
        .iter()
        .map(|&id| {
            let score = if ok {
                deduct(100, own.iter().copied().filter(|f| f.category == id))
            } else {
                0
            };
            (id, score)
        })
        .collect();
    let buckets: Scores = CATEGORY_WEIGHTS
        .iter()
        .map(|&(id, _)| {
            let score = if ok {
                deduct(
                    100,
                    own.iter()
                        .copied()
                        .filter(|f| weight_bucket(f.category) == id),
                )
            } else {
                0
            };
            (id, score)
        })
        .collect();
    PageCard {
        ok,
        score: weighted(&buckets),
        categories,
        buckets,
    }
}

/// Site score of each weighting bucket: the mean of the pages' bucket scores, less the
/// site-level findings folded into the bucket. This is the arithmetic behind the overall score,
/// exposed so an estimate of fixing a bucket can use the same numbers the audit used
/// (Orca item 782 review).
pub fn site_buckets(cards: &[PageCard], findings: &[Finding]) -> Scores {
    let site: Vec<&Finding> = findings.iter().filter(|f| f.url.is_none()).collect();
    let n = cards.len();
    CATEGORY_WEIGHTS
        .iter()
        .map(|&(id, _)| {
            let sum: u64 = cards
                .iter()
                .map(|c| u64::from(c.buckets.get(id).copied().unwrap_or(0)))
                .sum();
            let base = mean(sum, n);
            let score = deduct(
                base,
                site.iter()
                    .copied()
                    .filter(|f| weight_bucket(f.category) == id),
            );
            (id, score)
        })
        .collect()
}

/// Scores the site from its page cards and its site-level findings (those with no URL).
/// Returns the overall score and the site score of each canonical category.
pub fn site_card(start_url: &str, cards: &[PageCard], findings: &[Finding]) -> (u32, Scores) {
    let site: Vec<&Finding> = findings.iter().filter(|f| f.url.is_none()).collect();
    let n = cards.len();
    let categories: Scores = CATEGORY_IDS
        .iter()
        .map(|&id| {
            let sum: u64 = cards
                .iter()
                .map(|c| u64::from(c.categories.get(id).copied().unwrap_or(0)))
                .sum();
            let base = mean(sum, n);
            let score = deduct(base, site.iter().copied().filter(|f| f.category == id));
            (id, score)
        })
        .collect();
    let buckets = site_buckets(cards, findings);

    let mut score = weighted(&buckets);
    let start_noindex = findings
        .iter()
        .any(|f| f.code == "NOINDEX" && f.penalized && f.url.as_deref() == Some(start_url));
    let robots_blocks = findings
        .iter()
        .any(|f| f.code == "ROBOTS_BLOCKS_SITE" && f.penalized && f.url.is_none());
    if start_noindex || robots_blocks {
        score = score.min(20);
    }
    if !cards.iter().any(|c| c.ok) {
        score = 0;
    }
    (score, categories)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "https://ex.test/";
    const OTHER: &str = "https://ex.test/b";

    fn finding(
        category: &'static str,
        code: &'static str,
        severity: SignalSeverity,
        url: Option<&str>,
        penalized: bool,
    ) -> Finding {
        Finding {
            category,
            code,
            severity,
            message: code.to_string(),
            url: url.map(str::to_string),
            penalized,
            also: Vec::new(),
        }
    }

    fn warn(category: &'static str, code: &'static str, url: Option<&str>) -> Finding {
        finding(category, code, SignalSeverity::Warn, url, true)
    }

    fn fail(category: &'static str, code: &'static str, url: Option<&str>) -> Finding {
        finding(category, code, SignalSeverity::Fail, url, true)
    }

    #[test]
    fn a_folded_group_is_scored_once_at_its_most_severe_member() {
        // Two codes of one check on one page: the kept finding carries the higher severity, so
        // the group costs one Fail (30), not a Fail and a Warn (40), and not less than a Fail.
        let folded = crate::seo_rules::fold::fold_aliases(vec![
            warn("accessibility", "A11Y_BUTTON_NAME", Some(HOME)),
            fail("accessibility", "A11Y_SQ_BUTTON_NAME", Some(HOME)),
        ]);
        assert_eq!(folded.len(), 1);
        assert_eq!(folded[0].also, vec!["A11Y_SQ_BUTTON_NAME"]);
        let card = page_card(HOME, 200, &folded);
        assert_eq!(card.categories["accessibility"], 70);
    }

    fn cards_of(findings: &[Finding]) -> Vec<PageCard> {
        vec![
            page_card(HOME, 200, findings),
            page_card(OTHER, 200, findings),
        ]
    }

    #[test]
    fn every_legacy_and_current_category_string_maps_to_a_canonical_id() {
        // Every category string that appears in src/seo_rules and src/seo_audit.rs today,
        // plus the legacy names the scoring brief lists.
        let legacy = [
            ("Core SEO", "core"),
            ("Content", "content"),
            ("Social Media", "social"),
            ("HTML Validation", "html_validation"),
            ("Legal", "legal"),
            ("Structured Data", "structured_data"),
            ("E-E-A-T", "eeat"),
            ("AI Readiness", "ai_readiness"),
            ("core", "core"),
            ("content", "content"),
            ("links", "links"),
            ("images", "images"),
            ("crawlability", "crawlability"),
            ("technical", "technical"),
            ("redirects", "redirects"),
            ("structured_data", "structured_data"),
            ("performance", "performance"),
            ("accessibility", "accessibility"),
            ("security", "security"),
            ("social", "social"),
            ("eeat", "eeat"),
            ("url", "url"),
            ("mobile", "mobile"),
            ("i18n", "i18n"),
            ("legal", "legal"),
            ("local", "local"),
            ("analytics", "analytics"),
            ("integrity", "integrity"),
            ("ai_readiness", "ai_readiness"),
            ("html_validation", "html_validation"),
            ("js_rendering", "js_rendering"),
        ];
        for (raw, id) in legacy {
            assert_eq!(canonical_category(raw), id, "{raw}");
            assert!(CATEGORY_IDS.contains(&id), "{id} is a canonical id");
        }
        assert_eq!(canonical_category("CORE-SEO"), "core");
        assert_eq!(canonical_category("social media"), "social");
        assert_eq!(canonical_category("no such category"), "technical");
        assert_eq!(canonical_category(""), "technical");
    }

    #[test]
    fn weights_sum_to_100_and_name_only_weighted_ids() {
        let sum: u32 = CATEGORY_WEIGHTS.iter().map(|(_, w)| w).sum();
        assert_eq!(sum, 100);
        for (id, _) in CATEGORY_WEIGHTS {
            assert!(CATEGORY_IDS.contains(id), "{id} is canonical");
        }
        for folded in ["local", "analytics", "integrity"] {
            assert!(!CATEGORY_WEIGHTS.iter().any(|(id, _)| *id == folded));
            assert!(CATEGORY_WEIGHTS
                .iter()
                .any(|(id, _)| *id == weight_bucket(folded)));
        }
    }

    #[test]
    fn page_with_no_findings_scores_100() {
        let card = page_card(HOME, 200, &[]);
        assert_eq!(card.score, 100);
        assert_eq!(card.categories.len(), CATEGORY_IDS.len());
        assert!(card.categories.values().all(|&s| s == 100));
    }

    #[test]
    fn thirty_instances_of_one_warn_code_cost_the_same_as_one() {
        let one = vec![warn("content", "CONTENT_THIN", Some(HOME))];
        let many: Vec<Finding> = (0..30)
            .map(|_| warn("content", "CONTENT_THIN", Some(HOME)))
            .collect();
        let a = page_card(HOME, 200, &one);
        let b = page_card(HOME, 200, &many);
        assert_eq!(a.score, b.score);
        assert_eq!(a.categories["content"], 90);
        assert_eq!(b.categories["content"], 90);
    }

    #[test]
    fn each_distinct_fail_costs_30_and_each_distinct_warn_costs_10() {
        let findings = vec![
            fail("core", "A_FAIL", Some(HOME)),
            fail("core", "B_FAIL", Some(HOME)),
            fail("core", "B_FAIL", Some(HOME)),
            warn("core", "C_WARN", Some(HOME)),
        ];
        let card = page_card(HOME, 200, &findings);
        assert_eq!(card.categories["core"], 100 - 30 - 30 - 10);
    }

    #[test]
    fn one_pages_findings_never_change_another_page() {
        let mut all = vec![
            fail("core", "A_FAIL", Some(HOME)),
            warn("links", "A_WARN", Some(HOME)),
        ];
        let only_b = vec![warn("links", "B_WARN", Some(OTHER))];
        all.extend(only_b.iter().cloned());
        let alone = page_card(OTHER, 200, &only_b);
        let together = page_card(OTHER, 200, &all);
        assert_eq!(alone.score, together.score);
        assert_eq!(alone.categories, together.categories);
    }

    #[test]
    fn unpenalised_findings_change_nothing() {
        let quiet = vec![finding(
            "core",
            "AI_CRAWLER_BLOCKED",
            SignalSeverity::Fail,
            Some(HOME),
            false,
        )];
        let clean = page_card(HOME, 200, &[]);
        let noisy = page_card(HOME, 200, &quiet);
        assert_eq!(clean.score, noisy.score);
        assert_eq!(clean.categories, noisy.categories);
    }

    #[test]
    fn non_2xx_page_scores_zero_in_every_category() {
        let card = page_card(HOME, 404, &[]);
        assert!(!card.ok);
        assert_eq!(card.score, 0);
        assert!(card.categories.values().all(|&s| s == 0));
    }

    #[test]
    fn site_level_fail_lowers_only_its_category() {
        let clean = cards_of(&[]);
        let (base_score, base_cats) = site_card(HOME, &clean, &[]);
        let site_fail = vec![fail("core", "SITE_CORE_FAIL", None)];
        let (score, cats) = site_card(HOME, &clean, &site_fail);
        assert_eq!(base_cats["core"], 100);
        assert_eq!(cats["core"], 70);
        for id in CATEGORY_IDS {
            if id != "core" {
                assert_eq!(cats[id], base_cats[id], "{id} unchanged");
            }
        }
        assert!(score < base_score);
    }

    #[test]
    fn noindex_on_start_page_caps_site_at_20() {
        let findings = vec![fail("crawlability", "NOINDEX", Some(HOME))];
        let cards = cards_of(&findings);
        let (score, _) = site_card(HOME, &cards, &findings);
        assert_eq!(score, 20);
    }

    #[test]
    fn noindex_on_another_page_does_not_cap_the_site() {
        let findings = vec![fail("crawlability", "NOINDEX", Some(OTHER))];
        let cards = cards_of(&findings);
        let (score, _) = site_card(HOME, &cards, &findings);
        assert!(score > 20, "score {score}");
    }

    #[test]
    fn blocked_robots_caps_site_at_20() {
        let findings = vec![fail("crawlability", "ROBOTS_BLOCKS_SITE", None)];
        let cards = cards_of(&findings);
        let (score, _) = site_card(HOME, &cards, &findings);
        assert_eq!(score, 20);
    }

    #[test]
    fn site_with_no_2xx_page_scores_zero() {
        let cards = vec![page_card(HOME, 500, &[])];
        let (score, cats) = site_card(HOME, &cards, &[]);
        assert_eq!(score, 0);
        assert!(cats.values().all(|&s| s == 0));
    }

    #[test]
    fn folded_category_weighs_like_its_bucket() {
        let as_local = vec![warn("local", "LOCAL_X", Some(HOME))];
        let as_eeat = vec![warn("eeat", "LOCAL_X", Some(HOME))];
        let a = page_card(HOME, 200, &as_local);
        let b = page_card(HOME, 200, &as_eeat);
        assert_eq!(a.score, b.score);
        assert_eq!(a.categories["local"], 90, "own score is still reported");
        assert_eq!(a.categories["eeat"], 100);
    }
}
