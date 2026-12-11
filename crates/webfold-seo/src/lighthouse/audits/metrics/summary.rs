//! The `metrics` audit: every metric value of the run, in the debugdata of its details. Keys follow
//! Lighthouse's `metrics.js` where webfold holds the value. Whole-millisecond values are rounded
//! half up as `Math.round` does; CLS keeps its decimals.

use serde_json::{json, Map, Value};

use crate::lighthouse::artifacts::ObservedTimings;
use crate::lighthouse::audits::best_practices::common::{base, error, scored};
use crate::lighthouse::lantern::{MetricValue, Metrics};
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

pub(super) fn metrics(cx: &AuditCx<'_>) -> AuditResult {
    let out = base(
        "metrics",
        ScoreDisplayMode::Informative,
        "Metrics",
        "Every metric value for this page, simulated or observed.",
    );
    if let Some(reason) = &cx.artifacts.error {
        return error(out, format!("artifacts were not gathered: {reason}"));
    }
    if let Some(reason) = &cx.metrics.error {
        return error(out, reason.clone());
    }
    let mut out = scored(out, 1.0);
    if out.score_display_mode == ScoreDisplayMode::Error {
        return out;
    }
    let interactive = cx.metrics.interactive.as_ref().map_or(0.0, |v| v.value);
    out.numeric_value = Some(js_round(interactive));
    out.numeric_unit = Some("millisecond");
    let items = summary_items(cx.metrics, &cx.artifacts.observed);
    out.details = Some(json!({"type": "debugdata", "items": [Value::Object(items)]}));
    out
}

/// The summary's keys and values. A metric that has no value is left out, as Lighthouse leaves out
/// an undefined one.
fn summary_items(metrics: &Metrics, observed: &ObservedTimings) -> Map<String, Value> {
    let mut items = Map::new();
    let rounded: [(&str, Option<&MetricValue>); 7] = [
        (
            "firstContentfulPaint",
            metrics.first_contentful_paint.as_ref(),
        ),
        (
            "largestContentfulPaint",
            metrics.largest_contentful_paint.as_ref(),
        ),
        ("interactive", metrics.interactive.as_ref()),
        ("speedIndex", metrics.speed_index.as_ref()),
        ("totalBlockingTime", metrics.total_blocking_time.as_ref()),
        ("maxPotentialFID", metrics.max_potential_fid.as_ref()),
        ("timeToFirstByte", metrics.time_to_first_byte.as_ref()),
    ];
    for (key, value) in rounded {
        insert_rounded(&mut items, key, value.map(|v| v.value));
    }
    insert_decimal(
        &mut items,
        "cumulativeLayoutShift",
        metrics.cumulative_layout_shift.as_ref().map(|v| v.value),
    );
    let observed_ms = [
        ("observedFirstContentfulPaint", observed.fcp_ms),
        ("observedLargestContentfulPaint", observed.lcp_ms),
        ("observedDomContentLoaded", observed.dom_content_loaded_ms),
        ("observedLoad", observed.load_ms),
    ];
    for (key, value) in observed_ms {
        insert_rounded(&mut items, key, value);
    }
    insert_decimal(&mut items, "observedCumulativeLayoutShift", observed.cls);
    items
}

fn insert_rounded(items: &mut Map<String, Value>, key: &str, value: Option<f64>) {
    if let Some(v) = value.filter(|v| v.is_finite()) {
        items.insert(key.to_string(), json!(js_round(v)));
    }
}

fn insert_decimal(items: &mut Map<String, Value>, key: &str, value: Option<f64>) {
    if let Some(v) = value.filter(|v| v.is_finite()) {
        items.insert(key.to_string(), json!(v));
    }
}

/// `Math.round`: halves go up, so `-0.5` rounds to `0`, unlike `f64::round`.
fn js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}
