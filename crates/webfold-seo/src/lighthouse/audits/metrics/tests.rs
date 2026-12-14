//! Tests for the metric audits and the summary: curve points, missing values, display text and the
//! registration of every performance metric and insight.

use super::{format, AUDITS};
use crate::lighthouse::artifacts::Artifacts;
use crate::lighthouse::audits::insights;
use crate::lighthouse::config::{categories, score_curve};
use crate::lighthouse::lantern::{MetricValue, Metrics};
use crate::lighthouse::{AuditCx, AuditResult, FormFactor, ScoreDisplayMode, Settings};
use crate::seo_audit::SiteInputs;

/// The metric audits that score one `Metrics` value on a curve.
const METRIC_IDS: &[&str] = &[
    "first-contentful-paint",
    "largest-contentful-paint",
    "speed-index",
    "total-blocking-time",
    "cumulative-layout-shift",
    "interactive",
    "max-potential-fid",
];

/// Every id this group registers: the scored metrics, interaction to next paint, and the summary.
const REGISTERED_METRIC_IDS: &[&str] = &[
    "first-contentful-paint",
    "largest-contentful-paint",
    "speed-index",
    "total-blocking-time",
    "cumulative-layout-shift",
    "interactive",
    "max-potential-fid",
    "interaction-to-next-paint",
    "metrics",
];

struct Fixture {
    artifacts: Artifacts,
    metrics: Metrics,
    settings: Settings,
    inputs: SiteInputs,
}

impl Fixture {
    fn new(metrics: Metrics) -> Self {
        Self {
            artifacts: Artifacts::default(),
            metrics,
            settings: Settings::default(),
            inputs: SiteInputs::default(),
        }
    }

    fn cx(&self) -> AuditCx<'_> {
        AuditCx {
            artifacts: &self.artifacts,
            settings: &self.settings,
            metrics: &self.metrics,
            inputs: &self.inputs,
            findings: &[],
        }
    }
}

fn run(id: &str, cx: &AuditCx<'_>) -> AuditResult {
    let def = AUDITS
        .iter()
        .chain(insights::AUDITS)
        .find(|d| d.id == id)
        .unwrap_or_else(|| panic!("{id} is not registered"));
    (def.run)(cx)
}

fn value(v: f64, simulated: bool) -> Option<MetricValue> {
    Some(MetricValue {
        value: v,
        optimistic: None,
        pessimistic: None,
        simulated,
    })
}

/// A `Metrics` with the one field the audit `id` reads set to `v`.
fn metrics_with(id: &str, v: Option<MetricValue>) -> Metrics {
    let mut m = Metrics::default();
    match id {
        "first-contentful-paint" => m.first_contentful_paint = v,
        "largest-contentful-paint" => m.largest_contentful_paint = v,
        "speed-index" => m.speed_index = v,
        "total-blocking-time" => m.total_blocking_time = v,
        "cumulative-layout-shift" => m.cumulative_layout_shift = v,
        "interactive" => m.interactive = v,
        "max-potential-fid" => m.max_potential_fid = v,
        "interaction-to-next-paint" => m.interaction_to_next_paint = v,
        other => panic!("no metric field for {other}"),
    }
    m
}

fn close(actual: Option<f64>, expected: f64) {
    let actual = actual.unwrap_or(f64::NAN);
    assert!(
        (actual - expected).abs() < 1e-9,
        "expected {expected}, got {actual}"
    );
}

#[test]
fn value_at_p10_scores_0_9_and_median_scores_0_5() {
    for id in METRIC_IDS {
        let (p10, median) = score_curve(id, FormFactor::Mobile).expect("a curve");
        let at_p10 = Fixture::new(metrics_with(id, value(p10, true)));
        let result = run(id, &at_p10.cx());
        assert_eq!(result.score_display_mode, ScoreDisplayMode::Numeric, "{id}");
        close(result.score, 0.9);
        close(result.numeric_value, p10);

        let at_median = Fixture::new(metrics_with(id, value(median, true)));
        let result = run(id, &at_median.cx());
        assert_eq!(result.score_display_mode, ScoreDisplayMode::Numeric, "{id}");
        close(result.score, 0.5);
    }
}

#[test]
fn a_missing_value_is_an_error_with_the_simulators_reason() {
    for id in METRIC_IDS {
        let mut fixture = Fixture::new(metrics_with(id, None));
        fixture.metrics.error = Some("the simulation failed for test".to_string());
        let result = run(id, &fixture.cx());
        assert_eq!(result.score_display_mode, ScoreDisplayMode::Error, "{id}");
        assert_eq!(result.score, None, "{id}");
        assert_eq!(
            result.error_message.as_deref(),
            Some("the simulation failed for test"),
            "{id}"
        );
    }
}

#[test]
fn a_missing_value_without_a_reason_still_errors() {
    let fixture = Fixture::new(Metrics::default());
    let result = run("speed-index", &fixture.cx());
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Error);
    assert!(result
        .error_message
        .unwrap_or_default()
        .contains("speed-index"));
}

#[test]
fn a_non_finite_value_is_an_error_not_a_score() {
    let fixture = Fixture::new(metrics_with(
        "largest-contentful-paint",
        value(f64::NAN, true),
    ));
    let result = run("largest-contentful-paint", &fixture.cx());
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Error);
    assert_eq!(result.score, None);
}

#[test]
fn modelled_follows_simulation_except_for_webfold_models() {
    let simulated = Fixture::new(metrics_with("first-contentful-paint", value(1500.0, true)));
    assert!(run("first-contentful-paint", &simulated.cx()).modelled);
    let observed = Fixture::new(metrics_with("first-contentful-paint", value(1500.0, false)));
    assert!(!run("first-contentful-paint", &observed.cx()).modelled);
    // CLS and INP come from webfold's models whatever the simulated flag says.
    let cls = Fixture::new(metrics_with("cumulative-layout-shift", value(0.05, false)));
    assert!(run("cumulative-layout-shift", &cls.cx()).modelled);
    let inp = Fixture::new(metrics_with(
        "interaction-to-next-paint",
        value(180.0, false),
    ));
    assert!(run("interaction-to-next-paint", &inp.cx()).modelled);
}

#[test]
fn display_text_follows_lighthouse_formats() {
    use super::Shown;
    let nbsp = '\u{a0}';
    assert_eq!(
        format::display(Shown::Seconds, 2400.0),
        format!("2.4{nbsp}s")
    );
    assert_eq!(
        format::display(Shown::Seconds, 12_345.0),
        format!("12.3{nbsp}s")
    );
    assert_eq!(
        format::display(Shown::Milliseconds, 1234.0),
        format!("1,230{nbsp}ms")
    );
    assert_eq!(
        format::display(Shown::Milliseconds, 1235.0),
        format!("1,240{nbsp}ms")
    );
    assert_eq!(format::display(Shown::Unitless, 0.0996), "0.1");
    assert_eq!(format::display(Shown::Unitless, 0.25), "0.25");
    assert_eq!(format::display(Shown::Unitless, 0.0), "0");
}

#[test]
fn display_values_are_written_on_the_result() {
    let fixture = Fixture::new(metrics_with("first-contentful-paint", value(2400.0, true)));
    let result = run("first-contentful-paint", &fixture.cx());
    assert_eq!(result.numeric_unit, Some("millisecond"));
    assert_eq!(
        result.display_value.as_deref(),
        Some(format!("2.4{}s", '\u{a0}').as_str())
    );
    let cls = Fixture::new(metrics_with("cumulative-layout-shift", value(0.05, true)));
    let result = run("cumulative-layout-shift", &cls.cx());
    assert_eq!(result.numeric_unit, Some("unitless"));
}

#[test]
fn interaction_to_next_paint_is_not_applicable_without_an_interaction() {
    let fixture = Fixture::new(Metrics::default());
    let result = run("interaction-to-next-paint", &fixture.cx());
    assert_eq!(result.score_display_mode, ScoreDisplayMode::NotApplicable);
    assert_eq!(result.score, None);
}

#[test]
fn interaction_to_next_paint_scores_an_observed_interaction() {
    let fixture = Fixture::new(metrics_with(
        "interaction-to-next-paint",
        value(200.0, false),
    ));
    let result = run("interaction-to-next-paint", &fixture.cx());
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Numeric);
    close(result.score, 0.9);
}

#[test]
fn interaction_to_next_paint_is_an_error_when_the_measurement_failed() {
    let mut fixture = Fixture::new(Metrics::default());
    fixture.metrics.error = Some("simulation failed".to_string());
    let result = run("interaction-to-next-paint", &fixture.cx());
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Error);
}

#[test]
fn summary_lists_the_values_and_is_informative() {
    let mut m = metrics_with("first-contentful-paint", value(1500.4, true));
    m.interactive = value(7300.6, true);
    m.cumulative_layout_shift = value(0.0421, false);
    let fixture = Fixture::new(m);
    let result = run("metrics", &fixture.cx());
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Informative);
    assert_eq!(result.numeric_value, Some(7301.0));
    let details = result.details.expect("details");
    assert_eq!(details["type"], "debugdata");
    let items = &details["items"][0];
    assert_eq!(items["firstContentfulPaint"], 1500.0);
    assert_eq!(items["interactive"], 7301.0);
    assert_eq!(items["cumulativeLayoutShift"], 0.0421);
    assert!(items.get("speedIndex").is_none());
}

#[test]
fn summary_is_an_error_when_the_simulation_failed() {
    let mut fixture = Fixture::new(Metrics::default());
    fixture.metrics.error = Some("no network requests were recorded".to_string());
    let result = run("metrics", &fixture.cx());
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Error);
}

#[test]
fn every_performance_metric_and_insight_is_registered_once() {
    let perf = categories()
        .iter()
        .find(|c| c.id == "performance")
        .expect("performance category");
    let mut wanted: Vec<&str> = perf
        .audit_refs
        .iter()
        .map(|r| r.id)
        .filter(|id| REGISTERED_METRIC_IDS.contains(id) || id.ends_with("-insight"))
        .collect();
    wanted.sort_unstable();
    let mut registered: Vec<&str> = AUDITS
        .iter()
        .chain(insights::AUDITS)
        .map(|d| d.id)
        .filter(|id| wanted.contains(id))
        .collect();
    registered.sort_unstable();
    assert_eq!(
        registered, wanted,
        "registration differs from the performance refs"
    );
    for id in &wanted {
        let count = AUDITS
            .iter()
            .chain(insights::AUDITS)
            .filter(|d| d.id == *id)
            .count();
        assert_eq!(count, 1, "{id} is registered {count} times");
    }
}
