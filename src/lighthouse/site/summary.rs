//! What a run keeps of each page (`PageSummary`), and how many pages make a site (`SiteSummary`).
//!
//! The failure predicate lives here and nowhere else: an audit fails when it errored or when its
//! score is below [`PASS_SCORE`]. A weighted audit that fails is listed under its category. A
//! category with no score counts as failing for thresholds and budgets (see `site::run_job`), and
//! is left out of averages and medians.

use std::collections::{BTreeMap, BTreeSet};

use crate::lighthouse::lhr::Lhr;
use crate::lighthouse::{config, AuditResult, ScoreDisplayMode};

/// The score of the passing band, as Lighthouse's `PASS_THRESHOLD`.
pub const PASS_SCORE: f64 = 0.9;

/// The worst pages listed per category in a site summary.
pub const WORST_PAGES: usize = 5;

/// The six metrics the CSV and the reports show, by audit id.
pub const METRIC_IDS: [&str; 6] = [
    "first-contentful-paint",
    "speed-index",
    "largest-contentful-paint",
    "total-blocking-time",
    "cumulative-layout-shift",
    "interactive",
];

/// One audit's result, as a run keeps it.
#[derive(Debug, Clone, PartialEq)]
pub struct AuditLine {
    pub id: &'static str,
    pub title: String,
    pub score: Option<f64>,
    pub mode: ScoreDisplayMode,
    pub numeric_value: Option<f64>,
    pub numeric_unit: Option<&'static str>,
    pub display_value: Option<String>,
    pub error: Option<String>,
    pub modelled: bool,
}

impl AuditLine {
    fn from_result(a: &AuditResult) -> Self {
        Self {
            id: a.id,
            title: a.title.clone(),
            score: a.score,
            mode: a.score_display_mode,
            numeric_value: a.numeric_value,
            numeric_unit: a.numeric_unit,
            display_value: a.display_value.clone(),
            error: a.error_message.clone(),
            modelled: a.modelled,
        }
    }
}

/// True when the audit failed: it errored, or its score is below the pass band.
pub fn audit_fails(line: &AuditLine) -> bool {
    line.mode == ScoreDisplayMode::Error || line.score.is_some_and(|s| s < PASS_SCORE)
}

/// One page of a run, after the audit.
#[derive(Debug, Clone, PartialEq)]
pub struct PageSummary {
    pub url: String,
    /// Final HTTP status; 0 when the fetch failed.
    pub status: u16,
    /// Why the run as a whole failed on this page, when it did.
    pub runtime_error: Option<String>,
    /// Category id and score (0 to 1; `None` when unscored), in report order.
    pub categories: Vec<(&'static str, Option<f64>)>,
    /// Every audit that ran.
    pub audits: Vec<AuditLine>,
    /// `(category, audit id)` for each weighted audit that fails, in report order.
    pub failing: Vec<(&'static str, &'static str)>,
}

impl PageSummary {
    /// The summary of a page from its Lighthouse result.
    pub fn from_lhr(url: &str, status: u16, lhr: &Lhr) -> Self {
        let audits: Vec<AuditLine> = lhr.audits.iter().map(AuditLine::from_result).collect();
        let categories = lhr.categories.iter().map(|c| (c.id, c.score)).collect();
        let mut failing = Vec::new();
        for c in &lhr.categories {
            let Some(cfg) = config::categories().iter().find(|x| x.id == c.id) else {
                continue;
            };
            for r in cfg.audit_refs.iter().filter(|r| r.weight > 0.0) {
                let fails = audits
                    .iter()
                    .find(|a| a.id == r.id)
                    .is_some_and(audit_fails);
                if fails {
                    failing.push((c.id, r.id));
                }
            }
        }
        Self {
            url: url.to_string(),
            status,
            runtime_error: lhr.runtime_error.clone(),
            categories,
            audits,
            failing,
        }
    }

    /// The score of a category, flattened: `None` when unscored or not run.
    pub fn category(&self, id: &str) -> Option<f64> {
        self.categories
            .iter()
            .find(|(c, _)| *c == id)
            .and_then(|(_, s)| *s)
    }

    /// The audit with this id, when it ran.
    pub fn audit(&self, id: &str) -> Option<&AuditLine> {
        self.audits.iter().find(|a| a.id == id)
    }

    /// The six metric audits that ran, in [`METRIC_IDS`] order.
    pub fn metrics(&self) -> Vec<&AuditLine> {
        METRIC_IDS.iter().filter_map(|id| self.audit(id)).collect()
    }
}

/// One category across the pages of a site.
#[derive(Debug, Clone, PartialEq)]
pub struct CategorySummary {
    pub id: &'static str,
    /// Mean over the scored pages.
    pub average: Option<f64>,
    /// Median over the scored pages (mean of the two middle values for an even count).
    pub median: Option<f64>,
    /// The worst pages, lowest first; an unscored page sorts before every score.
    pub worst: Vec<(String, Option<f64>)>,
}

/// How many pages fail one audit.
#[derive(Debug, Clone, PartialEq)]
pub struct AuditFailure {
    pub id: &'static str,
    pub pages: usize,
    pub modelled: bool,
}

/// The site as a whole: one entry per category, and the audits that fail most often.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SiteSummary {
    pub pages: usize,
    pub categories: Vec<CategorySummary>,
    /// Most failing pages first, then by id.
    pub audit_failures: Vec<AuditFailure>,
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let n = values.len();
    Some(if n % 2 == 1 {
        values[n / 2]
    } else {
        (values[n / 2 - 1] + values[n / 2]) / 2.0
    })
}

/// Aggregate the pages of a run.
pub fn aggregate<'a>(pages: impl IntoIterator<Item = &'a PageSummary>) -> SiteSummary {
    let pages: Vec<&PageSummary> = pages.into_iter().collect();
    let mut ids: Vec<&'static str> = Vec::new();
    for p in &pages {
        for (id, _) in &p.categories {
            if !ids.contains(id) {
                ids.push(*id);
            }
        }
    }
    let categories = ids
        .iter()
        .map(|&id| {
            let scores: Vec<Option<f64>> = pages.iter().map(|p| p.category(id)).collect();
            let scored: Vec<f64> = scores.iter().flatten().copied().collect();
            let average =
                (!scored.is_empty()).then(|| scored.iter().sum::<f64>() / scored.len() as f64);
            let mut worst: Vec<(String, Option<f64>)> = pages
                .iter()
                .zip(&scores)
                .map(|(p, s)| (p.url.clone(), *s))
                .collect();
            worst.sort_by(|a, b| {
                a.1.unwrap_or(f64::NEG_INFINITY)
                    .total_cmp(&b.1.unwrap_or(f64::NEG_INFINITY))
                    .then_with(|| a.0.cmp(&b.0))
            });
            worst.truncate(WORST_PAGES);
            CategorySummary {
                id,
                average,
                median: median(scored),
                worst,
            }
        })
        .collect();

    // Each page counts once per audit, even when the audit is listed under two categories.
    let mut counts: BTreeMap<&'static str, (usize, bool)> = BTreeMap::new();
    for p in &pages {
        let failed: BTreeSet<&'static str> = p.failing.iter().map(|(_, id)| *id).collect();
        for id in failed {
            let modelled = p.audit(id).is_some_and(|a| a.modelled);
            let entry = counts.entry(id).or_insert((0, false));
            entry.0 += 1;
            entry.1 |= modelled;
        }
    }
    let mut audit_failures: Vec<AuditFailure> = counts
        .into_iter()
        .map(|(id, (pages, modelled))| AuditFailure {
            id,
            pages,
            modelled,
        })
        .collect();
    audit_failures.sort_by(|a, b| b.pages.cmp(&a.pages).then(a.id.cmp(b.id)));

    SiteSummary {
        pages: pages.len(),
        categories,
        audit_failures,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(url: &str, perf: Option<f64>, seo: Option<f64>) -> PageSummary {
        let mut categories = vec![("performance", perf)];
        categories.push(("seo", seo));
        PageSummary {
            url: url.into(),
            status: 200,
            runtime_error: None,
            categories,
            audits: Vec::new(),
            failing: Vec::new(),
        }
    }

    fn line(id: &'static str, mode: ScoreDisplayMode, score: Option<f64>) -> AuditLine {
        AuditLine {
            id,
            title: id.into(),
            score,
            mode,
            numeric_value: None,
            numeric_unit: None,
            display_value: None,
            error: None,
            modelled: false,
        }
    }

    #[test]
    fn failure_predicate_counts_errors_and_low_scores_only() {
        assert!(audit_fails(&line("a", ScoreDisplayMode::Error, None)));
        assert!(audit_fails(&line(
            "b",
            ScoreDisplayMode::Numeric,
            Some(0.89)
        )));
        assert!(!audit_fails(&line(
            "c",
            ScoreDisplayMode::Numeric,
            Some(0.9)
        )));
        assert!(!audit_fails(&line(
            "d",
            ScoreDisplayMode::NotApplicable,
            None
        )));
    }

    #[test]
    fn averages_medians_and_worst_pages_from_hand_made_scores() {
        let pages = vec![
            page("https://s.test/a", Some(0.9), Some(1.0)),
            page("https://s.test/b", Some(0.5), None),
            page("https://s.test/c", Some(0.7), Some(0.6)),
            page("https://s.test/d", None, Some(0.8)),
        ];
        let s = aggregate(&pages);
        assert_eq!(s.pages, 4);

        let perf = s.categories.iter().find(|c| c.id == "performance").unwrap();
        // (0.9 + 0.5 + 0.7) / 3 = 0.7; median of 0.5, 0.7, 0.9 is 0.7.
        assert!((perf.average.unwrap() - 0.7).abs() < 1e-9);
        assert!((perf.median.unwrap() - 0.7).abs() < 1e-9);
        // The unscored page sorts first, then the lowest score.
        assert_eq!(perf.worst[0], ("https://s.test/d".to_string(), None));
        assert_eq!(perf.worst[1].0, "https://s.test/b");

        let seo = s.categories.iter().find(|c| c.id == "seo").unwrap();
        // Scores 1.0, 0.6, 0.8 (the unscored page is left out): mean 0.8, median 0.8.
        assert!((seo.average.unwrap() - 0.8).abs() < 1e-9);
        assert!((seo.median.unwrap() - 0.8).abs() < 1e-9);
    }

    #[test]
    fn median_of_an_even_count_is_the_mean_of_the_middle_pair() {
        let pages = vec![
            page("https://s.test/a", Some(0.2), None),
            page("https://s.test/b", Some(0.4), None),
            page("https://s.test/c", Some(0.6), None),
            page("https://s.test/d", Some(1.0), None),
        ];
        let s = aggregate(&pages);
        let perf = &s.categories[0];
        assert!((perf.median.unwrap() - 0.5).abs() < 1e-9);
        assert!(s
            .categories
            .iter()
            .find(|c| c.id == "seo")
            .unwrap()
            .average
            .is_none());
    }

    #[test]
    fn audit_failures_count_pages_once_each() {
        let mut a = page("https://s.test/a", Some(0.1), None);
        a.failing = vec![("performance", "largest-contentful-paint"), ("seo", "x")];
        a.audits = vec![AuditLine {
            modelled: true,
            ..line(
                "largest-contentful-paint",
                ScoreDisplayMode::Numeric,
                Some(0.1),
            )
        }];
        let mut b = page("https://s.test/b", Some(0.1), None);
        b.failing = vec![("performance", "largest-contentful-paint")];
        let c = page("https://s.test/c", Some(1.0), None);
        let s = aggregate(&[a, b, c]);
        assert_eq!(s.audit_failures[0].id, "largest-contentful-paint");
        assert_eq!(s.audit_failures[0].pages, 2);
        assert!(s.audit_failures[0].modelled);
        assert_eq!(s.audit_failures[1].id, "x");
        assert_eq!(s.audit_failures[1].pages, 1);
    }

    #[test]
    fn worst_pages_are_capped() {
        let pages: Vec<PageSummary> = (0..9)
            .map(|i| page(&format!("https://s.test/{i}"), Some(i as f64 / 10.0), None))
            .collect();
        let s = aggregate(&pages);
        assert_eq!(s.categories[0].worst.len(), WORST_PAGES);
    }
}
