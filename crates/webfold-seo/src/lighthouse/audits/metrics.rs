//! Lighthouse audits, group `metrics`: the performance metrics and the `metrics` summary. See
//! `audits/mod.rs`.
//!
//! Each numeric metric reads one value from [`Metrics`] (Lantern's simulated figure, or an observed
//! one), scores it on Lighthouse's log-normal curve for the form factor and shows it the way
//! Lighthouse does. A metric with no value is an error that quotes the simulator's reason, never a
//! score. Cumulative Layout Shift and Interaction to Next Paint come from webfold's own models, so
//! they are always `modelled`.
//!
//! - `summary.rs`: the `metrics` audit, with every metric value in its debugdata.
//! - `format.rs`: the number formats of the display values.

mod format;
mod summary;
#[cfg(test)]
mod tests;

use crate::lighthouse::audits::best_practices::common::{base, error, not_applicable, scored};
use crate::lighthouse::config::score_curve;
use crate::lighthouse::lantern::{MetricValue, Metrics};
use crate::lighthouse::scoring::log_normal_score;
use crate::lighthouse::{AuditCx, AuditDef, AuditResult, ScoreDisplayMode};

/// The metric audits and the summary, one per line for the coverage script.
#[rustfmt::skip]
pub const AUDITS: &[AuditDef] = &[
    AuditDef { id: "first-contentful-paint", run: first_contentful_paint },
    AuditDef { id: "largest-contentful-paint", run: largest_contentful_paint },
    AuditDef { id: "speed-index", run: speed_index },
    AuditDef { id: "total-blocking-time", run: total_blocking_time },
    AuditDef { id: "cumulative-layout-shift", run: cumulative_layout_shift },
    AuditDef { id: "interactive", run: interactive },
    AuditDef { id: "max-potential-fid", run: max_potential_fid },
    AuditDef { id: "interaction-to-next-paint", run: interaction_to_next_paint },
    AuditDef { id: "metrics", run: summary::metrics },
];

/// How a metric's value is written in `display_value`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Seconds,
    Milliseconds,
    Unitless,
}

/// The fixed part of one numeric metric audit.
struct Spec {
    id: &'static str,
    title: &'static str,
    description: &'static str,
    shown: Shown,
}

/// The `Metrics` field a metric audit reads.
fn value_of<'a>(id: &str, metrics: &'a Metrics) -> Option<&'a MetricValue> {
    match id {
        "first-contentful-paint" => metrics.first_contentful_paint.as_ref(),
        "largest-contentful-paint" => metrics.largest_contentful_paint.as_ref(),
        "speed-index" => metrics.speed_index.as_ref(),
        "total-blocking-time" => metrics.total_blocking_time.as_ref(),
        "cumulative-layout-shift" => metrics.cumulative_layout_shift.as_ref(),
        "interactive" => metrics.interactive.as_ref(),
        "max-potential-fid" => metrics.max_potential_fid.as_ref(),
        "interaction-to-next-paint" => metrics.interaction_to_next_paint.as_ref(),
        _ => None,
    }
}

/// webfold's own layout-shift and interaction models supply these two values, so they are modelled
/// whatever the simulator reports.
fn always_modelled(id: &str) -> bool {
    matches!(id, "cumulative-layout-shift" | "interaction-to-next-paint")
}

/// A numeric metric audit: its value, or the reason there is none.
fn numeric_metric(cx: &AuditCx<'_>, spec: &Spec) -> AuditResult {
    let out = base(
        spec.id,
        ScoreDisplayMode::Numeric,
        spec.title,
        spec.description,
    );
    match value_of(spec.id, cx.metrics) {
        Some(value) => scored_metric(cx, out, spec, value),
        None => error(out, missing_reason(cx, spec.id)),
    }
}

fn missing_reason(cx: &AuditCx<'_>, id: &str) -> String {
    cx.metrics
        .error
        .clone()
        .unwrap_or_else(|| format!("{id}: the metric was not computed"))
}

/// Scores a value on the audit's curve and fills in the value, unit and display text.
fn scored_metric(
    cx: &AuditCx<'_>,
    out: AuditResult,
    spec: &Spec,
    value: &MetricValue,
) -> AuditResult {
    if !value.value.is_finite() {
        return error(
            out,
            format!("{}: the value is not a finite number", spec.id),
        );
    }
    let Some((p10, median)) = score_curve(spec.id, cx.settings.form_factor) else {
        return error(
            out,
            format!("{}: no scoring curve for this metric", spec.id),
        );
    };
    let mut out = scored(out, log_normal_score(p10, median, value.value));
    if out.score_display_mode == ScoreDisplayMode::Error {
        return out;
    }
    out.numeric_value = Some(value.value);
    out.numeric_unit = Some(match spec.shown {
        Shown::Unitless => "unitless",
        Shown::Seconds | Shown::Milliseconds => "millisecond",
    });
    out.display_value = Some(format::display(spec.shown, value.value));
    out.modelled = value.simulated || always_modelled(spec.id);
    out
}

fn first_contentful_paint(cx: &AuditCx<'_>) -> AuditResult {
    numeric_metric(
        cx,
        &Spec {
            id: "first-contentful-paint",
            title: "First Contentful Paint",
            description: "Time until the first text or image is painted.",
            shown: Shown::Seconds,
        },
    )
}

fn largest_contentful_paint(cx: &AuditCx<'_>) -> AuditResult {
    numeric_metric(
        cx,
        &Spec {
            id: "largest-contentful-paint",
            title: "Largest Contentful Paint",
            description: "Time until the largest text or image in the first view is painted.",
            shown: Shown::Seconds,
        },
    )
}

fn speed_index(cx: &AuditCx<'_>) -> AuditResult {
    numeric_metric(
        cx,
        &Spec {
            id: "speed-index",
            title: "Speed Index",
            description: "How quickly the visible content of the page is filled in.",
            shown: Shown::Seconds,
        },
    )
}

fn total_blocking_time(cx: &AuditCx<'_>) -> AuditResult {
    numeric_metric(
        cx,
        &Spec {
            id: "total-blocking-time",
            title: "Total Blocking Time",
            description: "Time the main thread was blocked long enough to delay input, between the first paint and interactivity.",
            shown: Shown::Milliseconds,
        },
    )
}

fn cumulative_layout_shift(cx: &AuditCx<'_>) -> AuditResult {
    numeric_metric(
        cx,
        &Spec {
            id: "cumulative-layout-shift",
            title: "Cumulative Layout Shift",
            description: "How much visible content moves unexpectedly while the page loads.",
            shown: Shown::Unitless,
        },
    )
}

fn interactive(cx: &AuditCx<'_>) -> AuditResult {
    numeric_metric(
        cx,
        &Spec {
            id: "interactive",
            title: "Time to Interactive",
            description: "Time until the page responds reliably to user input.",
            shown: Shown::Seconds,
        },
    )
}

fn max_potential_fid(cx: &AuditCx<'_>) -> AuditResult {
    numeric_metric(
        cx,
        &Spec {
            id: "max-potential-fid",
            title: "Max Potential First Input Delay",
            description:
                "The longest task after the first paint, which bounds how long an input can wait.",
            shown: Shown::Milliseconds,
        },
    )
}

/// The worst interaction latency. Not applicable when no interaction was observed; an error when
/// the measurement itself failed.
fn interaction_to_next_paint(cx: &AuditCx<'_>) -> AuditResult {
    let spec = Spec {
        id: "interaction-to-next-paint",
        title: "Interaction to Next Paint",
        description: "The slowest response to a user interaction that webfold dispatched.",
        shown: Shown::Milliseconds,
    };
    let out = base(
        spec.id,
        ScoreDisplayMode::Numeric,
        spec.title,
        spec.description,
    );
    if let Some(reason) = &cx.artifacts.error {
        return error(out, format!("artifacts were not gathered: {reason}"));
    }
    if let Some(reason) = &cx.metrics.error {
        return error(out, reason.clone());
    }
    match value_of(spec.id, cx.metrics) {
        Some(value) => scored_metric(cx, out, &spec, value),
        None => not_applicable(out),
    }
}
