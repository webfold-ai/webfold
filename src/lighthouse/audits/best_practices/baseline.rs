//! `baseline`: the web platform features the page uses, each with its Baseline status. The
//! feature list comes from `Artifacts::feature_usage`, a scan of the page's text, so it is a
//! heuristic; the statuses come from the table below. Informative: it never lowers the score.

use serde_json::{json, Value};

use crate::lighthouse::audits::best_practices::common::{base, scored, table};
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

/// Baseline status of each web-features id `artifacts::features` can emit, as of
/// 2026-11-12 (the web-features data bundled with Lighthouse 13.6.0).
/// `status unknown` marks an id the data does not carry under that name.
pub(super) const BASELINE_TABLE: &[(&str, &str)] = &[
    ("container-queries", "widely available"),
    ("has", "widely available"),
    ("is", "widely available"),
    ("where", "widely available"),
    ("cascade-layers", "widely available"),
    ("view-transitions", "newly available"),
    ("popover", "newly available"),
    ("dialog", "widely available"),
    ("subgrid", "widely available"),
    ("grid", "widely available"),
    ("flexbox", "widely available"),
    ("color-mix", "widely available"),
    ("oklch", "status unknown"),
    ("oklab", "widely available"),
    ("css-clamp", "status unknown"),
    ("text-wrap-balance", "newly available"),
    ("scroll-driven-animations", "newly available"),
    ("anchor-positioning", "limited availability"),
    ("backdrop-filter", "newly available"),
    ("aspect-ratio", "widely available"),
    ("dynamic-viewport-units", "status unknown"),
    ("logical-properties", "widely available"),
    ("css-variables", "status unknown"),
    ("prefers-reduced-motion", "widely available"),
    ("prefers-color-scheme", "widely available"),
    ("intersection-observer", "widely available"),
    ("resize-observer", "widely available"),
    ("service-workers", "widely available"),
    ("web-share", "status unknown"),
    ("structured-clone", "widely available"),
    ("declarative-shadow-dom", "widely available"),
    ("import-maps", "widely available"),
    ("speculation-rules", "limited availability"),
    ("es-modules", "status unknown"),
    ("loading-lazy", "widely available"),
    ("fetch-priority", "newly available"),
];

/// The status a feature id has in the table, or `status unknown` when the table lacks it.
fn status_of(id: &str) -> &'static str {
    BASELINE_TABLE
        .iter()
        .find(|(known, _)| *known == id)
        .map_or("status unknown", |(_, status)| status)
}

/// `baseline`: one row per web feature the page uses, with its Baseline status.
pub fn baseline(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "baseline",
        ScoreDisplayMode::Informative,
        "Baseline web features",
        "Lists the web platform features the page uses, with their Baseline availability.",
    );
    out.warnings.push(
        "The feature list is found by scanning the page's CSS, markup and scripts for each feature's text, so a feature named only in a comment or string is counted too."
            .to_string(),
    );
    let rows: Vec<Value> = cx
        .artifacts
        .feature_usage
        .iter()
        .map(|id| json!({"feature": id, "description": status_of(id)}))
        .collect();
    out.details = Some(table(
        &[
            ("feature", "text", "Feature"),
            ("description", "text", "Baseline status"),
        ],
        rows,
    ));
    scored(out, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_and_unknown_ids_resolve_to_a_status() {
        assert_eq!(status_of("has"), "widely available");
        assert_eq!(status_of("popover"), "newly available");
        assert_eq!(status_of("anchor-positioning"), "limited availability");
        assert_eq!(status_of("not-a-feature"), "status unknown");
    }

    #[test]
    fn every_table_id_is_unique() {
        let mut ids: Vec<&str> = BASELINE_TABLE.iter().map(|(id, _)| *id).collect();
        ids.sort_unstable();
        let before = ids.len();
        ids.dedup();
        assert_eq!(before, ids.len());
    }
}
