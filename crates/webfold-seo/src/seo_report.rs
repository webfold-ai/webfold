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
pub mod envelope;
pub mod extract;
pub mod fix_plan;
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
    /// The run directory of the persisted envelope (`envelope::persist`); `None` keeps the run
    /// in memory.
    pub run_dir: Option<std::path::PathBuf>,
    /// With a run directory, read each category back from its file (`envelope::resume`).
    pub resume: bool,
    /// Where `--apply-fixes` writes the fix plan's artefacts; `None` is the dry run.
    pub fixes_dir: Option<std::path::PathBuf>,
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
    .into_iter()
    .chain(fix_plan_fields(inputs, report, opts))
    .chain(envelope_fields(report, opts))
    .collect()
}

/// The fix plan (`fix_plan`): the artefacts the audit calls for, each with a dry-run preview, the
/// estimate that goes with them, and, under `--apply-fixes`, the files written.
fn fix_plan_fields(
    inputs: &SiteInputs,
    report: &SiteReport,
    opts: &ReportOptions,
) -> Vec<(String, JsonValue)> {
    let view = fix_plan::View::new(inputs, report);
    let fixes = fix_plan::build(&view, fix_plan::Category::DEFAULT_ON);
    let text = |s: &str| JsonValue::String(s.to_string());
    let items: Vec<JsonValue> = fixes
        .iter()
        .map(|f| {
            JsonValue::Object(vec![
                ("category".into(), text(f.category.name())),
                ("action".into(), text(f.action.name())),
                ("file_name".into(), text(&f.file_name)),
                ("description".into(), text(&f.description)),
                (
                    "preview".into(),
                    text(&fix_plan::preview(&f.content, fix_plan::PREVIEW_LINES)),
                ),
            ])
        })
        .collect();
    let mut fields = vec![(
        "fix_plan".into(),
        JsonValue::Object(vec![
            ("fixes".into(), JsonValue::Array(items)),
            (
                "estimate".into(),
                health::fix_estimate(report)
                    .as_ref()
                    .map_or(JsonValue::Null, |e| {
                        JsonValue::Object(vec![
                            ("before".into(), JsonValue::Number(f64::from(e.before))),
                            ("after".into(), JsonValue::Number(f64::from(e.after))),
                            (
                                "breakdown".into(),
                                JsonValue::Array(
                                    e.breakdown
                                        .iter()
                                        .map(|(id, points)| {
                                            JsonValue::Object(vec![
                                                ("category".into(), text(id)),
                                                ("points".into(), JsonValue::Number(*points)),
                                            ])
                                        })
                                        .collect(),
                                ),
                            ),
                        ])
                    }),
            ),
        ]),
    )];
    if let Some(dir) = &opts.fixes_dir {
        let applied = fix_plan::apply(&fixes, dir);
        fields.push((
            "fixes_applied".into(),
            match applied {
                Ok(paths) => {
                    JsonValue::Array(paths.iter().map(|p| text(&p.to_string_lossy())).collect())
                }
                Err(e) => JsonValue::String(format!("could not write the fixes: {e}")),
            },
        ));
    }
    fields
}

/// The persisted envelope (`envelope`): where it was written and, on `--resume`, what was read
/// back, rebuilt or found stale.
fn envelope_fields(report: &SiteReport, opts: &ReportOptions) -> Vec<(String, JsonValue)> {
    let Some(dir) = &opts.run_dir else {
        return Vec::new();
    };
    let names = |v: &[envelope::CategoryPayload]| {
        JsonValue::Array(
            v.iter()
                .map(|p| JsonValue::String(p.name.clone()))
                .collect(),
        )
    };
    let mut fields = Vec::new();
    if opts.resume {
        let resumed = envelope::resume(dir, report);
        fields.push((
            "envelope_resume".into(),
            JsonValue::Object(vec![
                ("kept".into(), names(&resumed.kept)),
                ("rebuilt".into(), names(&resumed.rebuilt)),
                (
                    "stale".into(),
                    JsonValue::Array(
                        resumed
                            .stale
                            .iter()
                            .map(|s| JsonValue::String(s.clone()))
                            .collect(),
                    ),
                ),
            ]),
        ));
    }
    let total = report.pages.len();
    fields.push((
        "envelope_dir".into(),
        match envelope::persist(dir, report, total) {
            Ok(paths) => JsonValue::Object(vec![
                (
                    "dir".into(),
                    JsonValue::String(dir.to_string_lossy().to_string()),
                ),
                (
                    "files".into(),
                    JsonValue::Array(
                        paths
                            .iter()
                            .map(|p| JsonValue::String(p.to_string_lossy().to_string()))
                            .collect(),
                    ),
                ),
            ]),
            Err(e) => JsonValue::String(format!("could not persist the run: {e}")),
        },
    ));
    fields
}
