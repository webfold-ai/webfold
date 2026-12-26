//! The rule policy: a JSON file that turns codes off, changes their severity, or stops them
//! from scoring, applied to the findings before the scores are computed.
//!
//! ```json
//! {"disable": ["CODE"], "severity": {"CODE": "fail|warn|info"}, "unscored": ["CODE"],
//!  "disable_categories": ["legal"], "only_categories": ["core", "links"]}
//! ```
//!
//! Unknown codes and categories do not stop the audit: they are listed in `warnings`, which the
//! report echoes as `policy_warnings`. Any other key, or a bad severity, is an error.

use std::collections::{BTreeMap, BTreeSet};

use crate::mcp::JsonValue;
use crate::seo::SignalSeverity;
use crate::seo_audit::PageScore;
use crate::seo_audit::{Finding, SiteInputs, SiteReport};
use crate::seo_score::{page_card, site_card, PageCard, CATEGORY_IDS};

/// The severity a policy can set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Fail,
    Warn,
    /// Reported, never scored.
    Info,
}

/// A parsed policy. `warnings` lists the codes and categories the policy names that webfold does
/// not know.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Policy {
    pub disable: BTreeSet<String>,
    pub severity: BTreeMap<String, Level>,
    pub unscored: BTreeSet<String>,
    pub disable_categories: BTreeSet<String>,
    pub only_categories: BTreeSet<String>,
    pub warnings: Vec<String>,
}

impl Policy {
    /// True when the policy changes nothing.
    pub fn is_noop(&self) -> bool {
        self.disable.is_empty()
            && self.severity.is_empty()
            && self.unscored.is_empty()
            && self.disable_categories.is_empty()
            && self.only_categories.is_empty()
    }

    /// Parse a policy document. Unknown codes and categories are recorded in `warnings`.
    #[cfg(feature = "native")]
    pub fn from_json(text: &str) -> Result<Policy, String> {
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|e| format!("policy is not JSON: {e}"))?;
        let object = value.as_object().ok_or("policy must be a JSON object")?;
        const KEYS: [&str; 5] = [
            "disable",
            "severity",
            "unscored",
            "disable_categories",
            "only_categories",
        ];
        if let Some(bad) = object.keys().find(|k| !KEYS.contains(&k.as_str())) {
            return Err(format!("unknown policy key {bad:?}"));
        }
        let strings = |key: &str| -> Result<BTreeSet<String>, String> {
            match object.get(key) {
                None => Ok(BTreeSet::new()),
                Some(serde_json::Value::Array(items)) => items
                    .iter()
                    .map(|v| {
                        v.as_str()
                            .map(str::to_string)
                            .ok_or_else(|| format!("{key} must list strings"))
                    })
                    .collect(),
                Some(_) => Err(format!("{key} must be an array")),
            }
        };
        let mut policy = Policy {
            disable: strings("disable")?,
            unscored: strings("unscored")?,
            disable_categories: strings("disable_categories")?,
            only_categories: strings("only_categories")?,
            ..Policy::default()
        };
        match object.get("severity") {
            None => {}
            Some(serde_json::Value::Object(map)) => {
                for (code, level) in map {
                    let level = match level.as_str() {
                        Some("fail") => Level::Fail,
                        Some("warn") => Level::Warn,
                        Some("info") => Level::Info,
                        _ => {
                            return Err(format!(
                                "severity for {code} must be \"fail\", \"warn\" or \"info\""
                            ))
                        }
                    };
                    policy.severity.insert(code.clone(), level);
                }
            }
            Some(_) => return Err("severity must be an object".to_string()),
        }
        policy.validate();
        Ok(policy)
    }

    /// Record the unknown codes and categories in `warnings`.
    pub fn validate(&mut self) {
        let known: BTreeSet<&str> = super::catalogue::table_codes().collect();
        let codes = self
            .disable
            .iter()
            .chain(self.unscored.iter())
            .chain(self.severity.keys());
        let mut warnings: Vec<String> = codes
            .filter(|c| !known.contains(c.as_str()))
            .map(|c| format!("unknown finding code {c} (not in the rule catalogue)"))
            .collect();
        let categories = self
            .disable_categories
            .iter()
            .chain(self.only_categories.iter());
        warnings.extend(
            categories
                .filter(|c| !CATEGORY_IDS.contains(&c.as_str()))
                .map(|c| format!("unknown category {c} (not a canonical category)")),
        );
        warnings.sort();
        warnings.dedup();
        self.warnings = warnings;
    }

    /// The policy as JSON, for the report's `policy` field.
    pub fn to_json(&self) -> JsonValue {
        let list = |set: &BTreeSet<String>| {
            JsonValue::Array(set.iter().cloned().map(JsonValue::String).collect())
        };
        let severity = self
            .severity
            .iter()
            .map(|(code, level)| {
                let name = match level {
                    Level::Fail => "fail",
                    Level::Warn => "warn",
                    Level::Info => "info",
                };
                (code.clone(), JsonValue::String(name.to_string()))
            })
            .collect();
        JsonValue::Object(vec![
            ("disable".into(), list(&self.disable)),
            ("severity".into(), JsonValue::Object(severity)),
            ("unscored".into(), list(&self.unscored)),
            ("disable_categories".into(), list(&self.disable_categories)),
            ("only_categories".into(), list(&self.only_categories)),
        ])
    }

    /// Apply the policy to one finding. `None` when the finding is dropped.
    fn transform(&self, mut f: Finding) -> Option<Finding> {
        if self.disable.contains(f.code) || self.disable_categories.contains(f.category) {
            return None;
        }
        if !self.only_categories.is_empty() && !self.only_categories.contains(f.category) {
            return None;
        }
        if let Some(level) = self.severity.get(f.code) {
            match level {
                Level::Fail => f.severity = SignalSeverity::Fail,
                Level::Warn => f.severity = SignalSeverity::Warn,
                Level::Info => {
                    f.severity = SignalSeverity::Pass;
                    f.penalized = false;
                }
            }
        }
        if self.unscored.contains(f.code) {
            f.penalized = false;
        }
        Some(f)
    }
}

/// Apply a policy to a finished audit. Findings are filtered and re-levelled, then every score
/// is computed again from the policy's findings. An empty policy returns `report` unchanged.
pub fn apply(inputs: &SiteInputs, report: SiteReport, policy: &Policy) -> SiteReport {
    if policy.is_noop() {
        return report;
    }
    let findings: Vec<Finding> = report
        .findings
        .into_iter()
        .filter_map(|f| policy.transform(f))
        .collect();
    rescore(inputs, findings)
}

/// The scoring tail of `crate::seo_audit::audit`, run over a finding list: page cards, the site
/// card, per-page tallies and category tallies. Given the findings `audit` produced, it returns
/// the same report.
pub fn rescore(inputs: &SiteInputs, findings: Vec<Finding>) -> SiteReport {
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
        .map(|(p, card)| {
            let (fails, warns) = tally(
                findings
                    .iter()
                    .filter(|f| f.url.as_deref() == Some(p.url.as_str())),
            );
            PageScore {
                url: p.url.clone(),
                status: p.status,
                score: card.score,
                fails,
                warns,
                category_scores: card.categories,
            }
        })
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

fn tally<'a>(findings: impl Iterator<Item = &'a Finding>) -> (usize, usize) {
    findings
        .filter(|f| f.penalized)
        .fold((0, 0), |(fails, warns), f| match f.severity {
            SignalSeverity::Fail => (fails + 1, warns),
            SignalSeverity::Warn => (fails, warns + 1),
            SignalSeverity::Pass => (fails, warns),
        })
}
