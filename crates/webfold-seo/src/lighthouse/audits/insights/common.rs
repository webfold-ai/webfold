//! The shape every `*-insight` audit shares: the port of Lighthouse's `adaptInsightToAuditProduct`
//! (`core/audits/insights/insight-audit.js`). An insight judges one page and returns a [`Verdict`];
//! [`adapt`] turns the verdict into the audit result, with the score mode, score, numeric value,
//! display text and metric savings that Lighthouse derives from the model's state.
//!
//! Also here: the helpers the insight groups share (the main document, savings through Lantern, the
//! checklist shape, and the byte and millisecond formats).

use serde_json::{json, Map, Value};

use crate::lighthouse::artifacts::NetworkRequest;
use crate::lighthouse::audits::best_practices::common::{base, error, not_applicable, scored};
use crate::lighthouse::lantern::{savings, WhatIf};
use crate::lighthouse::scoring::{metric_savings_score, quantize_metric_savings};
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

/// The metric an insight's category adds a zero savings entry for (Lighthouse's `insight.category`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Category {
    All,
    Lcp,
    Inp,
    Cls,
}

/// The state a model reports (`insight.state`): `pass` and `fail` judge the page, `informative`
/// reports without judging.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum State {
    Pass,
    Fail,
    Informative,
}

/// The fixed part of one insight audit.
pub(super) struct Spec {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub category: Category,
    /// The metric whose savings is the numeric value for insights that state one in milliseconds
    /// (`FCP` for the document, font and render-blocking insights, `LCP` for the LCP ones, `INP`
    /// for the viewport one). `None` for the rest.
    pub key: Option<&'static str>,
}

/// What an insight's judgement of the page is.
pub(super) enum Verdict {
    /// The model has no result for this page.
    NotApplicable,
    /// A fact the judgement needs was not gathered; the reason names it.
    Error(String),
    Judged(Insight),
}

/// A model's result for one page.
pub(super) struct Insight {
    pub state: State,
    /// The metric savings the model computes (`metricSavings`), or `None` when it computes none,
    /// which makes the audit numeric.
    pub savings: Option<Vec<(&'static str, f64)>>,
    /// Bytes the model says are wasted (`wastedBytes`), when it reports them.
    pub wasted_bytes: Option<f64>,
    /// A numeric value the insight states itself, with its unit.
    pub numeric: Option<(f64, &'static str)>,
    pub details: Value,
    pub warnings: Vec<String>,
    /// True when a figure comes from webfold's model and not a measurement.
    pub modelled: bool,
}

impl Insight {
    /// A judged insight with no savings, no numeric value and no warnings.
    pub(super) fn plain(state: State, details: Value) -> Self {
        Self {
            state,
            savings: None,
            wasted_bytes: None,
            numeric: None,
            details,
            warnings: Vec::new(),
            modelled: false,
        }
    }
}

/// Runs one insight: a page whose artifacts were not gathered is an error before any judgement is
/// made, then the judgement is adapted to the audit result.
pub(super) fn run_insight(
    spec: &Spec,
    cx: &AuditCx<'_>,
    judge: fn(&AuditCx<'_>) -> Verdict,
) -> AuditResult {
    if let Some(reason) = &cx.artifacts.error {
        return adapt(
            spec,
            Verdict::Error(format!("artifacts were not gathered: {reason}")),
        );
    }
    adapt(spec, judge(cx))
}

/// Turns a verdict into the audit result, as Lighthouse's `adaptInsightToAuditProduct` does.
pub(super) fn adapt(spec: &Spec, verdict: Verdict) -> AuditResult {
    let out = base(
        spec.id,
        ScoreDisplayMode::Informative,
        spec.title,
        spec.description,
    );
    match verdict {
        Verdict::NotApplicable => not_applicable(out),
        Verdict::Error(reason) => error(out, reason),
        Verdict::Judged(insight) => finish(spec, out, insight),
    }
}

fn finish(spec: &Spec, out: AuditResult, insight: Insight) -> AuditResult {
    // The model's savings, plus the zero that the category adds when the model has no entry for
    // its metric (Lighthouse adds it whether or not the model reports savings).
    let mut raw = insight.savings.clone().unwrap_or_default();
    if let Some(key) = category_key(spec.category) {
        if !raw.iter().any(|(k, _)| *k == key) {
            raw.push((key, 0.0));
        }
    }
    let quantized = quantize_metric_savings(&raw);
    let passed = insight.state == State::Pass;

    let (mode, raw_score) = match insight.state {
        State::Informative => (ScoreDisplayMode::Informative, 0.0),
        State::Pass | State::Fail => match insight.savings {
            Some(_) => (
                ScoreDisplayMode::MetricSavings,
                metric_savings_score(passed, &quantized),
            ),
            None => (ScoreDisplayMode::Numeric, if passed { 1.0 } else { 0.0 }),
        },
    };
    let mut out = scored(
        AuditResult {
            score_display_mode: mode,
            ..out
        },
        raw_score,
    );
    if out.score_display_mode == ScoreDisplayMode::Error {
        return out;
    }

    // The key metric's savings, as the model states them before quantisation.
    let key_ms = spec
        .key
        .map(|key| raw.iter().find(|(k, _)| *k == key).map_or(0.0, |(_, v)| *v));
    let wasted_bytes = insight.wasted_bytes;
    if let Some((value, unit)) = insight.numeric {
        out.numeric_value = Some(value);
        out.numeric_unit = Some(unit);
    } else if let Some(ms) = key_ms {
        out.numeric_value = Some(ms);
        out.numeric_unit = Some("millisecond");
    } else if let Some(bytes) = wasted_bytes {
        out.numeric_value = Some(bytes);
        out.numeric_unit = Some("byte");
    }
    out.display_value = match (wasted_bytes, key_ms) {
        (Some(bytes), _) if bytes != 0.0 => Some(format!(
            "Estimated savings of {:.1}\u{a0}KiB",
            bytes / 1024.0
        )),
        (_, Some(ms)) if ms != 0.0 => Some(format!("Estimated savings of {ms:.0}\u{a0}ms")),
        _ => None,
    };
    out.metric_savings = quantized;
    out.details = Some(insight.details);
    out.warnings = insight.warnings;
    out.modelled = insight.modelled;
    out
}

fn category_key(category: Category) -> Option<&'static str> {
    match category {
        Category::All => None,
        Category::Lcp => Some("LCP"),
        Category::Inp => Some("INP"),
        Category::Cls => Some("CLS"),
    }
}

/// The error verdict when a fact the audit requires was not gathered. Optional facts are not
/// checked here.
pub(super) fn fact_gap(
    cx: &AuditCx<'_>,
    needs: &[crate::lighthouse::artifacts::Fact],
) -> Option<Verdict> {
    crate::lighthouse::audits::best_practices::common::fact_gap(cx.artifacts, needs)
        .map(Verdict::Error)
}

/// The main document's request index: the first document request whose URL is the page's main
/// document. `None` when the page has no such request.
pub(super) fn main_document(cx: &AuditCx<'_>) -> Option<usize> {
    let wanted = cx.artifacts.url.main_document_url.as_str();
    cx.artifacts
        .network_requests
        .iter()
        .position(|r| {
            r.resource_type == crate::lighthouse::artifacts::ResourceType::Document
                && r.url == wanted
        })
        .or_else(|| {
            cx.artifacts.network_requests.iter().position(|r| {
                r.resource_type == crate::lighthouse::artifacts::ResourceType::Document
            })
        })
}

/// Lantern's FCP and LCP savings for a set of wasted bytes, as `(metric, ms)` pairs.
pub(super) fn lantern_savings(
    cx: &AuditCx<'_>,
    wasted: Vec<(usize, u64)>,
) -> Vec<(&'static str, f64)> {
    lantern_change(
        cx,
        WhatIf {
            wasted_bytes: wasted,
            ..WhatIf::default()
        },
    )
}

/// Lantern's FCP and LCP savings for any change to the load. A change with nothing in it saves
/// nothing, so the simulator is not run.
pub(super) fn lantern_change(cx: &AuditCx<'_>, change: WhatIf) -> Vec<(&'static str, f64)> {
    if change.wasted_bytes.is_empty() && change.deferred.is_empty() && change.removed.is_empty() {
        return vec![("FCP", 0.0), ("LCP", 0.0)];
    }
    let s = savings(cx.artifacts, cx.settings, &change);
    vec![("FCP", s.fcp_ms), ("LCP", s.lcp_ms)]
}

/// The request's URL as the model writes it, plus its index.
pub(super) fn request_index(requests: &[NetworkRequest], url: &str) -> Option<usize> {
    requests.iter().position(|r| r.url == url)
}

/// Lighthouse's checklist details: each item keyed by name, with a label and a pass value.
pub(super) fn checklist(items: &[(&str, &str, bool)]) -> Value {
    let mut map = Map::new();
    for (key, label, value) in items {
        map.insert((*key).to_string(), json!({"label": label, "value": value}));
    }
    json!({"type": "checklist", "items": map})
}
