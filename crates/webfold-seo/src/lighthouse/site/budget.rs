//! CI budgets: `{"categories": {...}, "metrics": {...}, "audits": {...}}`.
//!
//! - `categories`: a minimum score from 0 to 100 per category id.
//! - `metrics`: a maximum value per metric audit id, in the audit's unit (milliseconds for the
//!   timing metrics, unitless for CLS).
//! - `audits`: `"pass"` for each audit that must pass. An audit that does not apply
//!   (`notApplicable`) passes; an errored, failing or missing audit does not.
//!
//! A value that was not measured never passes a budget.

use serde_json::Value;

use super::summary::{PageSummary, METRIC_IDS};
use crate::lighthouse::{audits, config, ScoreDisplayMode};

/// A parsed budget file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Budget {
    /// Category id and minimum score, 0 to 100.
    pub categories: Vec<(&'static str, f64)>,
    /// Metric audit id and maximum value.
    pub metrics: Vec<(&'static str, f64)>,
    /// Audit ids that must pass.
    pub audits: Vec<&'static str>,
}

const TOP_KEYS: [&str; 3] = ["categories", "metrics", "audits"];

fn static_id<'a>(
    wanted: &str,
    known: impl Iterator<Item = &'a &'static str>,
) -> Option<&'static str> {
    known.copied().find(|k| *k == wanted)
}

/// Parse the text of a budget file. Unknown keys are errors, so a typo cannot silently disable a
/// budget.
pub fn parse(text: &str) -> Result<Budget, String> {
    let root: Value =
        serde_json::from_str(text).map_err(|e| format!("budget file is not JSON: {e}"))?;
    let obj = root
        .as_object()
        .ok_or("budget file must be a JSON object")?;
    if let Some(key) = obj.keys().find(|k| !TOP_KEYS.contains(&k.as_str())) {
        return Err(format!(
            "budget file: unknown key {key:?} (use categories, metrics or audits)"
        ));
    }
    let mut budget = Budget::default();

    if let Some(v) = obj.get("categories") {
        let map = v
            .as_object()
            .ok_or("budget: categories must be an object")?;
        let ids: Vec<&'static str> = config::categories().iter().map(|c| c.id).collect();
        for (key, value) in map {
            let id = static_id(key, ids.iter())
                .ok_or_else(|| format!("budget: unknown category {key:?}"))?;
            let min = value
                .as_f64()
                .filter(|n| (0.0..=100.0).contains(n))
                .ok_or_else(|| format!("budget: category {key} needs a score from 0 to 100"))?;
            budget.categories.push((id, min));
        }
    }

    if let Some(v) = obj.get("metrics") {
        let map = v.as_object().ok_or("budget: metrics must be an object")?;
        for (key, value) in map {
            let id = static_id(key, METRIC_IDS.iter())
                .ok_or_else(|| format!("budget: unknown metric {key:?}"))?;
            let max = value
                .as_f64()
                .filter(|n| *n >= 0.0)
                .ok_or_else(|| format!("budget: metric {key} needs a non-negative number"))?;
            budget.metrics.push((id, max));
        }
    }

    if let Some(v) = obj.get("audits") {
        let map = v.as_object().ok_or("budget: audits must be an object")?;
        let ids: Vec<&'static str> = audits::all().iter().map(|a| a.id).collect();
        for (key, value) in map {
            let id = static_id(key, ids.iter())
                .ok_or_else(|| format!("budget: unknown audit {key:?}"))?;
            if value.as_str() != Some("pass") {
                return Err(format!("budget: audit {key} must be \"pass\""));
            }
            budget.audits.push(id);
        }
    }
    Ok(budget)
}

/// The budget breaks on this page: one message per broken line. An empty result means the page
/// meets the budget.
pub fn check_page(budget: &Budget, page: &PageSummary) -> Vec<String> {
    let mut out = Vec::new();
    for &(id, min) in &budget.categories {
        match page.category(id) {
            None => out.push(format!("{id}: not scored (budget {min:.0})")),
            Some(s) if s * 100.0 < min => {
                out.push(format!(
                    "{id}: {:.0} is below the budget {min:.0}",
                    s * 100.0
                ));
            }
            Some(_) => {}
        }
    }
    for &(id, max) in &budget.metrics {
        match page.audit(id).and_then(|a| a.numeric_value.map(|v| (a, v))) {
            None => out.push(format!("{id}: not measured (budget {max:.0})")),
            Some((a, v)) if v > max => {
                let unit = a.numeric_unit.unwrap_or("");
                let tag = if a.modelled { " (modelled)" } else { "" };
                out.push(format!(
                    "{id}: {v:.0} {unit} is over the budget {max:.0}{tag}"
                ));
            }
            Some(_) => {}
        }
    }
    for &id in &budget.audits {
        match page.audit(id) {
            None => out.push(format!("{id}: did not run")),
            Some(a) if a.mode == ScoreDisplayMode::NotApplicable => {}
            Some(a) if a.mode == ScoreDisplayMode::Error => {
                let why = a.error.as_deref().unwrap_or("error");
                out.push(format!("{id}: errored: {why}"));
            }
            Some(a) => match a.score {
                Some(s) if s >= super::summary::PASS_SCORE => {}
                Some(s) => out.push(format!("{id}: scored {:.0}, not a pass", s * 100.0)),
                None => out.push(format!("{id}: not scored, not a pass")),
            },
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lighthouse::site::summary::AuditLine;

    fn page(perf: Option<f64>, lcp: Option<f64>, modelled: bool) -> PageSummary {
        let mut audits = Vec::new();
        if let Some(v) = lcp {
            audits.push(AuditLine {
                id: "largest-contentful-paint",
                title: "LCP".into(),
                score: Some(0.9),
                mode: ScoreDisplayMode::Numeric,
                numeric_value: Some(v),
                numeric_unit: Some("millisecond"),
                display_value: None,
                error: None,
                modelled,
            });
        }
        audits.push(AuditLine {
            id: "is-on-https",
            title: "HTTPS".into(),
            score: None,
            mode: ScoreDisplayMode::Error,
            numeric_value: None,
            numeric_unit: None,
            display_value: None,
            error: Some("missing the final URL".into()),
            modelled: false,
        });
        PageSummary {
            url: "https://b.test/".into(),
            status: 200,
            runtime_error: None,
            categories: vec![("performance", perf)],
            audits,
            failing: Vec::new(),
        }
    }

    const FULL: &str = r#"{
        "categories": {"performance": 90, "seo": 80},
        "metrics": {"largest-contentful-paint": 2500},
        "audits": {"is-on-https": "pass"}
    }"#;

    #[test]
    fn parses_every_section_and_rejects_bad_keys() {
        let b = parse(FULL).expect("valid budget");
        assert_eq!(b.categories.len(), 2);
        assert_eq!(b.metrics, vec![("largest-contentful-paint", 2500.0)]);
        assert_eq!(b.audits, vec!["is-on-https"]);
        assert!(parse("[]").is_err());
        assert!(parse(r#"{"catgories": {}}"#)
            .unwrap_err()
            .contains("unknown key"));
        assert!(parse(r#"{"categories": {"speed": 90}}"#)
            .unwrap_err()
            .contains("unknown category"));
        assert!(parse(r#"{"categories": {"seo": 101}}"#).is_err());
        assert!(parse(r#"{"metrics": {"fcp-ms": 1}}"#)
            .unwrap_err()
            .contains("unknown metric"));
        assert!(parse(r#"{"metrics": {"interactive": -1}}"#).is_err());
        assert!(parse(r#"{"audits": {"is-on-https": "fail"}}"#).is_err());
        assert!(parse(r#"{"audits": {"no-such-audit": "pass"}}"#).is_err());
        assert!(parse("{not json").is_err());
    }

    #[test]
    fn a_page_inside_every_limit_passes() {
        let b = parse(
            r#"{"categories": {"performance": 90}, "metrics": {"largest-contentful-paint": 2500}}"#,
        )
        .unwrap();
        assert!(check_page(&b, &page(Some(0.95), Some(2000.0), false)).is_empty());
    }

    #[test]
    fn a_page_over_a_limit_is_listed_with_the_reason() {
        let b = parse(FULL).unwrap();
        let msgs = check_page(&b, &page(Some(0.5), Some(3100.0), true));
        assert!(
            msgs.iter()
                .any(|m| m.starts_with("performance: 50 is below")),
            "{msgs:?}"
        );
        assert!(
            msgs.iter()
                .any(|m| m.contains("over the budget 2500") && m.contains("(modelled)")),
            "{msgs:?}"
        );
        assert!(
            msgs.iter().any(|m| m.starts_with("seo: not scored")),
            "{msgs:?}"
        );
        assert!(
            msgs.iter().any(|m| m.contains("is-on-https: errored")),
            "{msgs:?}"
        );
    }

    #[test]
    fn an_unmeasured_value_never_passes() {
        let b = parse(r#"{"metrics": {"largest-contentful-paint": 2500}}"#).unwrap();
        let msgs = check_page(&b, &page(None, None, false));
        assert_eq!(msgs.len(), 1);
        assert!(msgs[0].contains("not measured"));
    }
}
