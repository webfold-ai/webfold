//! Reporting for the site audit: the per-page table, exports, audit history and diff, the rule
//! catalogue and policy, and the custom extractor.
//!
//! The audit itself is unchanged: `crate::mcp::site_audit` judges the crawl, then calls
//! `policy::apply` and appends `report_fields` to the JSON report. The options that reach it
//! (policy, extractor selectors, search strings) are a `ReportOptions` passed down the call path
//! explicitly, so parallel audits never share options.
//!
//! Module map:
//! - `catalogue`: every finding code, its category, severity and scoring (`webfold seo-rules`).
//! - `policy`: the policy file and its application (`seo-audit --policy`).
//! - `pages`: the per-page table (`pages_table` in the report).
//! - `extract`: the custom extractor (`--extract`, `--search`).
//! - `html`, `graph`: the HTML readers and the link graph the table uses.
//! - `export`, `history`, `diff`: work on the report JSON, so they need `serde_json` (native).

pub mod catalogue;
pub mod extract;
pub mod graph;
pub mod health;
pub mod html;
pub mod launch;
pub mod pages;
pub mod policy;

#[cfg(feature = "native")]
pub mod diff;
#[cfg(feature = "native")]
pub mod export;
#[cfg(feature = "native")]
pub mod history;

#[cfg(test)]
mod tests;

use crate::mcp::JsonValue;
use crate::seo_audit::{SiteInputs, SiteReport};

/// Options for one audit run that affect what the report contains.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReportOptions {
    pub policy: policy::Policy,
    pub extract: Vec<extract::Selector>,
    pub search: Vec<String>,
}

/// The fields `crate::mcp::site_audit` appends to the JSON report: the per-page table and its
/// column order, the extractor results, and the policy with its warnings.
pub fn report_fields(
    inputs: &SiteInputs,
    report: &SiteReport,
    opts: &ReportOptions,
) -> Vec<(String, JsonValue)> {
    let extractions = extract::run(inputs, &opts.extract, &opts.search);
    let rows = pages::table_with(inputs, &report.findings, &extractions);
    let (columns, body) = pages::to_json(&rows);
    vec![
        ("pages_table_columns".into(), columns),
        ("pages_table".into(), body),
        (
            "extractions".into(),
            JsonValue::Array(
                extractions
                    .iter()
                    .map(extract::Extraction::to_json)
                    .collect(),
            ),
        ),
        ("policy".into(), opts.policy.to_json()),
        (
            "remediations".into(),
            JsonValue::Array(
                report
                    .findings
                    .iter()
                    .enumerate()
                    .filter_map(|(index, finding)| {
                        let r = catalogue::remediation(finding.code)?;
                        Some(JsonValue::Object(vec![
                            ("finding_index".into(), JsonValue::Number(index as f64)),
                            ("code".into(), JsonValue::String(finding.code.into())),
                            (
                                "catalogue_version".into(),
                                JsonValue::String(catalogue::CATALOGUE_VERSION.into()),
                            ),
                            ("fix_prompt".into(), JsonValue::String(r.fix_prompt.into())),
                            (
                                "verification".into(),
                                JsonValue::String(r.verification.into()),
                            ),
                            (
                                "evidence_limit".into(),
                                JsonValue::String(r.evidence_limit.into()),
                            ),
                            ("automatic_execution".into(), JsonValue::Bool(false)),
                        ]))
                    })
                    .collect(),
            ),
        ),
        (
            "policy_warnings".into(),
            JsonValue::Array(
                opts.policy
                    .warnings
                    .iter()
                    .cloned()
                    .map(JsonValue::String)
                    .collect(),
            ),
        ),
    ]
}
