//! Core Web Vitals field data: the shapes of the two public sources and the official verdicts.
//!
//! A behavioral port of the source suite's `field_data.py` (everyinfra/seo-skills; see
//! ATTRIBUTION.md): the parsing of a PageSpeed Insights v5 response and of a Chrome UX Report
//! (CrUX) record, the metric names both use, the official thresholds with their inclusive
//! boundaries, and the request shapes of the two APIs. Nothing here talks to the network; the
//! lab side of the audit is `seo_probe::vitals` (modelled from webfold's own render), and this
//! module judges whatever field data a caller hands it.
//!
//! - Field (CrUX, 28 days of real users, p75) and lab (Lighthouse) values are parsed and kept
//!   apart; a value is labelled with its source.
//! - Canonical values are milliseconds for LCP, INP, TTFB, FCP and TBT and a decimal for CLS.
//!   PSI writes CLS in hundredths (`CUMULATIVE_LAYOUT_SHIFT_SCORE`, 5 is 0.05), so it is divided
//!   by 100 on the way in; CrUX writes the CLS p75 as a two-decimal string.
//! - Verdicts (inclusive boundaries): LCP good ≤ 2.5 s, needs improvement ≤ 4 s; INP ≤ 200 ms,
//!   ≤ 500 ms; CLS ≤ 0.1, ≤ 0.25; TTFB (reference) ≤ 0.8 s, ≤ 1.8 s; FCP (reference) ≤ 1.8 s,
//!   ≤ 3 s; TBT (lab, reference) ≤ 200 ms, ≤ 600 ms.
//! - Only a poor LCP, INP or CLS in the field is a failing outcome; the reference metrics are
//!   reported and never fail.
//! - The two sources merge with PSI's page-level value first and CrUX filling the gaps
//!   (`merge_field`), and the source label names the ones that contributed (`psi+crux`).
//! - The traffic funnel's CSV (`cwv_csv`) is `URL,LCP,CLS,DCL`, one row per URL in first-seen
//!   order, LCP and CLS from the field p75 and DCL approximated by the lab FCP, each to three
//!   places; a URL collected under both strategies keeps its mobile row.

use std::collections::BTreeMap;
use std::fmt;

use serde_json::{Map, Value};

pub mod client;


/// The metrics both sources report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Metric {
    Lcp,
    Inp,
    Cls,
    Ttfb,
    Fcp,
    Tbt,
}

impl Metric {
    /// The six metrics, field order first (TBT is lab only).
    pub const ALL: [Metric; 6] = [
        Metric::Lcp,
        Metric::Inp,
        Metric::Cls,
        Metric::Ttfb,
        Metric::Fcp,
        Metric::Tbt,
    ];

    /// The three that decide an outcome.
    pub const CORE: [Metric; 3] = [Metric::Lcp, Metric::Inp, Metric::Cls];

    pub fn name(self) -> &'static str {
        match self {
            Metric::Lcp => "LCP",
            Metric::Inp => "INP",
            Metric::Cls => "CLS",
            Metric::Ttfb => "TTFB",
            Metric::Fcp => "FCP",
            Metric::Tbt => "TBT",
        }
    }

    /// `(good, needs improvement)` thresholds on the canonical value.
    pub fn thresholds(self) -> (f64, f64) {
        match self {
            Metric::Lcp => (2500.0, 4000.0),
            Metric::Inp => (200.0, 500.0),
            Metric::Cls => (0.1, 0.25),
            Metric::Ttfb => (800.0, 1800.0),
            Metric::Fcp => (1800.0, 3000.0),
            Metric::Tbt => (200.0, 600.0),
        }
    }

    /// Whether the metric is measured in the field; TBT is a lab measurement.
    pub fn is_field(self) -> bool {
        self != Metric::Tbt
    }
}

impl fmt::Display for Metric {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The official verdict of one value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Good,
    NeedsImprovement,
    Poor,
}

impl Verdict {
    pub fn name(self) -> &'static str {
        match self {
            Verdict::Good => "good",
            Verdict::NeedsImprovement => "needs_improvement",
            Verdict::Poor => "poor",
        }
    }
}

/// The official verdict of a canonical value, boundaries inclusive: exactly 2.5 s is good,
/// exactly 4 s is still needs improvement.
pub fn verdict(metric: Metric, value: f64) -> Verdict {
    let (good, needs_improvement) = metric.thresholds();
    if value <= good {
        Verdict::Good
    } else if value <= needs_improvement {
        Verdict::NeedsImprovement
    } else {
        Verdict::Poor
    }
}

/// A canonical value as a person reads it: LCP, FCP and TTFB in seconds to three decimals, INP
/// and TBT in whole milliseconds, CLS to three decimals.
pub fn display(metric: Metric, canonical: f64) -> (String, &'static str) {
    match metric {
        Metric::Cls => (format!("{:.3}", canonical), ""),
        Metric::Inp | Metric::Tbt => (format!("{}", canonical.round() as i64), "ms"),
        _ => (format!("{:.3}", canonical / 1000.0), "s"),
    }
}

/// A field value: the p75 and, from PSI, the category Google already assigned to it.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldValue {
    pub p75: f64,
    /// PSI's own `category` for the metric, when the source gives one.
    pub category: Option<String>,
}

/// A lab value from a Lighthouse run.
#[derive(Debug, Clone, PartialEq)]
pub struct LabValue {
    pub canonical: f64,
    pub verdict: Verdict,
    /// Lighthouse's 0..=1 score, when it gives one.
    pub score: Option<f64>,
}

/// The field data of one URL, by metric.
pub type Field = BTreeMap<Metric, FieldValue>;
/// The lab data of one URL, by metric.
pub type Lab = BTreeMap<Metric, LabValue>;

/// PSI `loadingExperience.metrics` keys, as the two sources name them.
fn psi_field_key(key: &str) -> Option<Metric> {
    Some(match key {
        "LARGEST_CONTENTFUL_PAINT_MS" => Metric::Lcp,
        "CUMULATIVE_LAYOUT_SHIFT_SCORE" => Metric::Cls,
        "INTERACTION_TO_NEXT_PAINT" => Metric::Inp,
        "EXPERIMENT_TIME_TO_FIRST_BYTE" => Metric::Ttfb,
        "FIRST_CONTENTFUL_PAINT_MS" => Metric::Fcp,
        _ => return None,
    })
}

/// Lighthouse audit ids; the INP audit is experimental and has two ids, the first found wins.
fn psi_lab_audit(id: &str) -> Option<(Metric, usize)> {
    Some(match id {
        "largest-contentful-paint" => (Metric::Lcp, 0),
        "cumulative-layout-shift" => (Metric::Cls, 0),
        "total-blocking-time" => (Metric::Tbt, 0),
        "first-contentful-paint" => (Metric::Fcp, 0),
        "experimental-interaction-to-next-paint" => (Metric::Inp, 1),
        "interaction-to-next-paint" => (Metric::Inp, 2),
        _ => return None,
    })
}

/// CrUX `record.metrics` keys. `softnav` selects the experimental soft-navigation metrics.
pub fn crux_metric_key(key: &str, softnav: bool) -> Option<Metric> {
    Some(match (key, softnav) {
        ("largest_contentful_paint", false) => Metric::Lcp,
        ("cumulative_layout_shift", false) => Metric::Cls,
        ("interaction_to_next_paint", false) => Metric::Inp,
        ("experimental_time_to_first_byte", false) => Metric::Ttfb,
        ("first_contentful_paint", false) => Metric::Fcp,
        ("experimental_largest_contentful_paint_with_softnavs", true) => Metric::Lcp,
        ("experimental_interaction_to_next_paint_with_softnavs", true) => Metric::Inp,
        ("experimental_cumulative_layout_shift_with_softnavs", true) => Metric::Cls,
        ("experimental_first_contentful_paint_with_softnavs", true) => Metric::Fcp,
        _ => return None,
    })
}

/// The CrUX metrics to request, as the API spells them.
pub fn crux_metrics(softnav: bool) -> Vec<&'static str> {
    [
        "largest_contentful_paint",
        "cumulative_layout_shift",
        "interaction_to_next_paint",
        "experimental_time_to_first_byte",
        "first_contentful_paint",
        "experimental_largest_contentful_paint_with_softnavs",
        "experimental_interaction_to_next_paint_with_softnavs",
        "experimental_cumulative_layout_shift_with_softnavs",
        "experimental_first_contentful_paint_with_softnavs",
    ]
    .into_iter()
    .filter(|k| crux_metric_key(k, softnav).is_some())
    .collect()
}

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// PSI's `loadingExperience` (CrUX page-level field data) by metric. CLS arrives in hundredths
/// and is normalised. A metric without a percentile is left out.
pub fn parse_psi_field(loading_experience: &Value) -> Field {
    let mut out = Field::new();
    let Some(metrics) = loading_experience.get("metrics").and_then(Value::as_object) else {
        return out;
    };
    for (key, m) in metrics {
        let Some(metric) = psi_field_key(key) else {
            continue;
        };
        let Some(percentile) = m.get("percentile").and_then(number) else {
            continue;
        };
        let p75 = if metric == Metric::Cls {
            percentile / 100.0
        } else {
            percentile
        };
        out.insert(
            metric,
            FieldValue {
                p75,
                category: m
                    .get("category")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            },
        );
    }
    out
}

/// PSI's `lighthouseResult.audits` (lab data) by metric, with the verdict of each value.
pub fn parse_psi_lab(lighthouse_result: &Value) -> Lab {
    let mut out: Lab = Lab::new();
    let mut inp_rank = usize::MAX;
    let Some(audits) = lighthouse_result.get("audits").and_then(Value::as_object) else {
        return out;
    };
    // Deterministic order: by metric, then by the audit's preference among same-metric ids.
    let mut found: Vec<(Metric, usize, &Value)> = Vec::new();
    for (id, audit) in audits {
        if let Some((metric, rank)) = psi_lab_audit(id) {
            found.push((metric, rank, audit));
        }
    }
    found.sort_by_key(|(metric, rank, _)| (*metric, *rank));
    for (metric, rank, audit) in found {
        if metric == Metric::Inp {
            if rank >= inp_rank {
                continue;
            }
            inp_rank = rank;
        }
        let Some(canonical) = audit.get("numericValue").and_then(number) else {
            continue;
        };
        if out.contains_key(&metric) && metric != Metric::Inp {
            continue;
        }
        out.insert(
            metric,
            LabValue {
                canonical,
                verdict: verdict(metric, canonical),
                score: audit.get("score").and_then(number),
            },
        );
    }
    out
}

/// A CrUX `record` by metric: the p75 of each requested metric. The CLS p75 is a two-decimal
/// string; the others are integer milliseconds. `percentiles` is an object or a one-item list.
pub fn parse_crux(record: &Value, softnav: bool) -> Field {
    let mut out = Field::new();
    let Some(metrics) = record
        .get("record")
        .and_then(|r| r.get("metrics"))
        .and_then(Value::as_object)
    else {
        return out;
    };
    for (key, m) in metrics {
        let Some(metric) = crux_metric_key(key, softnav) else {
            continue;
        };
        let Some(percentiles) = m.get("percentiles") else {
            continue;
        };
        let p75 = match percentiles {
            Value::Object(_) => percentiles.get("p75"),
            Value::Array(items) => items.first().and_then(|first| first.get("p75")),
            _ => None,
        };
        if let Some(p75) = p75.and_then(number) {
            out.insert(
                metric,
                FieldValue {
                    p75,
                    category: None,
                },
            );
        }
    }
    out
}

/// Which of the two APIs supplied a field value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Psi,
    Crux,
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Source::Psi => "psi",
            Source::Crux => "crux",
        })
    }
}

/// The field data of one URL from both APIs, each value with its source: PSI's page-level
/// value first, CrUX filling the metrics PSI did not report (the source's `collect`).
pub type Merged = BTreeMap<Metric, (FieldValue, Source)>;

/// Merge the two field sources: PSI's page-level value wins a metric, CrUX fills the gaps.
/// The label of the merged set is `psi+crux` when both contributed, `psi` or `crux` when one
/// did, and empty when neither did.
pub fn merge_field(psi: &Field, crux: &Field) -> Merged {
    let mut out = Merged::new();
    for (metric, v) in psi {
        out.insert(*metric, (v.clone(), Source::Psi));
    }
    for (metric, v) in crux {
        out.entry(*metric)
            .or_insert_with(|| (v.clone(), Source::Crux));
    }
    out
}

/// The `source` label of a merged set: the sources that contributed, PSI first.
pub fn source_label(merged: &Merged) -> String {
    let has = |s: Source| merged.values().any(|(_, src)| *src == s);
    [
        (Source::Psi, has(Source::Psi)),
        (Source::Crux, has(Source::Crux)),
    ]
    .into_iter()
    .filter(|(_, yes)| *yes)
    .map(|(s, _)| s.to_string())
    .collect::<Vec<_>>()
    .join("+")
}

/// The field metrics whose p75 is poor. Only these make an outcome fail.
pub fn core_poor(field: &Field) -> Vec<Metric> {
    Metric::CORE
        .into_iter()
        .filter(|m| {
            field
                .get(m)
                .is_some_and(|v| verdict(*m, v.p75) == Verdict::Poor)
        })
        .collect()
}

/// Which query a CrUX request makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CruxScope {
    Page(String),
    Origin(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormFactor {
    Phone,
    Desktop,
}

impl FormFactor {
    pub fn name(self) -> &'static str {
        match self {
            FormFactor::Phone => "PHONE",
            FormFactor::Desktop => "DESKTOP",
        }
    }
}

/// Percent-encode a query value: unreserved characters stay, everything else becomes `%XX`.
fn encode_query(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// The PageSpeed Insights URL for one target: `strategy` is `mobile` or `desktop`; the key is
/// appended only when given (the keyless pool works at a low quota).
pub fn psi_request_url(url: &str, strategy: &str, key: Option<&str>) -> String {
    let mut out = format!(
        "https://www.googleapis.com/pagespeedonline/v5/runPagespeed?url={}&strategy={strategy}",
        encode_query(url)
    );
    if let Some(key) = key {
        out.push_str("&key=");
        out.push_str(&encode_query(key));
    }
    out
}

/// The CrUX `records:queryRecord` POST body: the page or the origin, the form factor and the
/// metrics, as the API documents them (gRPC transcoding, a JSON body).
pub fn crux_request_body(scope: &CruxScope, form_factor: FormFactor, softnav: bool) -> Value {
    let mut body = Map::new();
    match scope {
        CruxScope::Page(url) => {
            body.insert("url".into(), Value::String(url.clone()));
        }
        CruxScope::Origin(origin) => {
            body.insert("origin".into(), Value::String(origin.clone()));
        }
    }
    body.insert(
        "formFactor".into(),
        Value::String(form_factor.name().to_string()),
    );
    body.insert(
        "metrics".into(),
        Value::Array(
            crux_metrics(softnav)
                .into_iter()
                .map(|m| Value::String(m.to_string()))
                .collect(),
        ),
    );
    Value::Object(body)
}

/// Why an API call failed, in the terms the source names: a quota or permission answer asks for
/// a key or a lower rate; a missing record is a note, not an error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiFailure {
    /// HTTP 429 or 403: add a key or slow down.
    Quota,
    /// HTTP 404 from CrUX: no data for this URL; not an error.
    NoData,
    /// Any other non-2xx status.
    Status(u16),
}

impl ApiFailure {
    /// Classify a response status.
    pub fn of(status: u16) -> Option<ApiFailure> {
        match status {
            200..=299 => None,
            404 => Some(ApiFailure::NoData),
            403 | 429 => Some(ApiFailure::Quota),
            other => Some(ApiFailure::Status(other)),
        }
    }

    pub fn hint(&self) -> &'static str {
        match self {
            ApiFailure::Quota => "add an API key or lower the request rate",
            ApiFailure::NoData => "no field data for this URL yet",
            ApiFailure::Status(_) => "the API did not answer",
        }
    }
}

/// The outcome of a field-data pass over one URL, as the source's exit codes read: `Pass`
/// (nothing poor in the core three), `Fail` (a poor LCP, INP or CLS in the field), or
/// `NoData` (neither source returned anything).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Pass,
    Fail(Vec<Metric>),
    NoData,
}

/// Judge one URL's collected data.
pub fn outcome(field: &Field, lab: &Lab) -> Outcome {
    if field.is_empty() && lab.is_empty() {
        return Outcome::NoData;
    }
    let poor = core_poor(field);
    if poor.is_empty() {
        Outcome::Pass
    } else {
        Outcome::Fail(poor)
    }
}

/// One row of the CSV the traffic funnel reads: `URL,LCP,CLS,DCL` with LCP and CLS from the
/// field p75 and DCL approximated by the lab FCP, each a seconds-or-decimal value to three
/// places (the source's `%.3f`: 2.500, 0.100, 1.500); an empty cell where there is no value.
/// One CSV field, escaped as a CSV writer escapes it: a value with a comma, a double quote or a
/// line break is wrapped in double quotes, and a double quote inside is doubled. A URL may legally
/// contain a comma (`https://example.test/catalog/a,b`), which would otherwise split the cell
/// (Orca item 782 review).
pub fn csv_field(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

pub fn csv_row(url: &str, field: &Field, lab: &Lab) -> String {
    let lcp = field
        .get(&Metric::Lcp)
        .map(|v| format!("{:.3}", v.p75 / 1000.0))
        .unwrap_or_default();
    let cls = field
        .get(&Metric::Cls)
        .map(|v| format!("{:.3}", v.p75))
        .unwrap_or_default();
    let dcl = lab
        .get(&Metric::Fcp)
        .map(|v| format!("{:.3}", v.canonical / 1000.0))
        .unwrap_or_default();
    format!("{},{lcp},{cls},{dcl}", csv_field(url))
}

/// One URL's data under one strategy (`mobile` or `desktop`), as `cwv_csv` receives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strategy {
    Mobile,
    Desktop,
}

impl Strategy {
    /// The name the PSI API and the source's output use.
    pub fn name(self) -> &'static str {
        match self {
            Strategy::Mobile => "mobile",
            Strategy::Desktop => "desktop",
        }

    }
}

/// One collected row: a URL, its strategy and its field and lab data.
pub struct Collected<'a> {
    pub url: &'a str,
    pub strategy: Strategy,
    pub field: &'a Field,
    pub lab: &'a Lab,
}

/// The CSV the traffic funnel reads from rows collected under one or both strategies: the
/// `URL,LCP,CLS,DCL` header, then one row per URL in first-seen order. A URL collected under
/// both strategies keeps one row, the mobile one, because Search ranks by the mobile CWV.
pub fn cwv_csv(rows: &[Collected<'_>]) -> Vec<String> {
    let mut out: Vec<String> = vec!["URL,LCP,CLS,DCL".to_string()];
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for r in rows {
        let line = csv_row(r.url, r.field, r.lab);
        match seen.get(r.url) {
            Some(&index) => {
                if r.strategy == Strategy::Mobile {
                    out[index + 1] = line;
                }
            }
            None => {
                seen.insert(r.url, out.len() - 1);
                out.push(line);
            }
        }
    }
    out
}

/// A line of text per metric for a person: `LCP 2.5 s good (field)` or `LCP 2.1 s good (lab)`.
pub fn render(field: &Field, lab: &Lab) -> Vec<String> {
    let mut lines = Vec::new();
    for metric in Metric::ALL {
        if let Some(v) = field.get(&metric) {
            let (shown, unit) = display(metric, v.p75);
            let category = v
                .category
                .as_deref()
                .map(|c| format!(" ({c})"))
                .unwrap_or_default();
            lines.push(format!(
                "{metric} {shown} {unit} {} (field){category}",
                verdict(metric, v.p75).name()
            ));
        }
        if let Some(v) = lab.get(&metric) {
            let (shown, unit) = display(metric, v.canonical);
            lines.push(format!(
                "{metric} {shown} {unit} {} (lab)",
                v.verdict.name()
            ));
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // ── `test_psi_field_vs_lab_separated`, `test_psi_no_field_data` ─────────────────────

    #[test]
    fn psi_field_and_lab_are_parsed_apart() {
        let psi = json!({
            "loadingExperience": {"metrics": {
                "LARGEST_CONTENTFUL_PAINT_MS": {"percentile": 3120, "category": "NEEDS_IMPROVEMENT"},
                "CUMULATIVE_LAYOUT_SHIFT_SCORE": {"percentile": 5, "category": "FAST"},
                "INTERACTION_TO_NEXT_PAINT": {"percentile": 180, "category": "FAST"},
                "EXPERIMENT_TIME_TO_FIRST_BYTE": {"percentile": 700},
                "FIRST_CONTENTFUL_PAINT_MS": {"percentile": 1900}
            }},
            "lighthouseResult": {"audits": {
                "largest-contentful-paint": {"numericValue": 2400.5, "score": 0.9},
                "cumulative-layout-shift": {"numericValue": 0.05, "score": 1},
                "total-blocking-time": {"numericValue": 310.2, "score": 0.7},
                "experimental-interaction-to-next-paint": {"numericValue": 213.0, "score": 0.9},
                "interaction-to-next-paint": {"numericValue": 999.0, "score": 0.1},
                "first-contentful-paint": {"numericValue": 1750.0, "score": 0.95}
            }}
        });
        let field = parse_psi_field(&psi["loadingExperience"]);
        // CLS arrives in hundredths and is normalised
        assert_eq!(field[&Metric::Cls].p75, 0.05);
        assert_eq!(field[&Metric::Lcp].p75, 3120.0);
        assert_eq!(
            field[&Metric::Lcp].category.as_deref(),
            Some("NEEDS_IMPROVEMENT")
        );
        assert_eq!(field[&Metric::Inp].p75, 180.0);
        assert_eq!(field.len(), 5);
        // the lab side is separate, with its own values and verdicts
        let lab = parse_psi_lab(&psi["lighthouseResult"]);
        assert_eq!(lab[&Metric::Lcp].canonical, 2400.5);
        assert_eq!(lab[&Metric::Lcp].verdict, Verdict::Good);
        assert_eq!(lab[&Metric::Lcp].score, Some(0.9));
        assert_eq!(lab[&Metric::Tbt].verdict, Verdict::NeedsImprovement);
        // the experimental INP audit id wins over the other one
        assert_eq!(lab[&Metric::Inp].canonical, 213.0);
        assert_eq!(lab.len(), 5);
        assert_eq!(
            verdict(Metric::Lcp, field[&Metric::Lcp].p75),
            Verdict::NeedsImprovement
        );
    }

    #[test]
    fn psi_without_field_data_gives_an_empty_field_and_the_lab_still_reads() {
        let psi = json!({
            "loadingExperience": {"metrics": {}},
            "lighthouseResult": {"audits": {"largest-contentful-paint": {"numericValue": 1200.0}}}
        });
        assert!(parse_psi_field(&psi["loadingExperience"]).is_empty());
        assert!(parse_psi_field(&json!({})).is_empty());
        assert_eq!(parse_psi_lab(&psi["lighthouseResult"]).len(), 1);
        // an audit with no numericValue is skipped
        let lab = parse_psi_lab(&json!({"audits": {"cumulative-layout-shift": {"score": 1}}}));
        assert!(lab.is_empty());
        // a metric present in PSI without a percentile is left out
        let field = parse_psi_field(
            &json!({"metrics": {"LARGEST_CONTENTFUL_PAINT_MS": {"category": "FAST"}}}),
        );
        assert!(field.is_empty());
    }

    // ── `test_crux_p75_parsing` ──────────────────────────────────────────────────────────

    #[test]
    fn crux_p75_is_parsed_from_object_and_list_percentiles() {
        let record = json!({"record": {"metrics": {
            "largest_contentful_paint": {"percentiles": {"p75": 2900}},
            "cumulative_layout_shift": {"percentiles": {"p75": "0.23"}},
            "interaction_to_next_paint": {"percentiles": [{"p75": 310}]}
        }}});
        let field = parse_crux(&record, false);
        assert_eq!(field[&Metric::Lcp].p75, 2900.0);
        assert_eq!(field[&Metric::Cls].p75, 0.23);
        assert_eq!(field[&Metric::Inp].p75, 310.0);
        assert_eq!(field.len(), 3);
        // a soft-navigation record names the experimental keys
        let soft = json!({"record": {"metrics": {
            "experimental_first_contentful_paint_with_softnavs": {"percentiles": {"p75": 1500}},
            "largest_contentful_paint": {"percentiles": {"p75": 2900}}
        }}});
        let field = parse_crux(&soft, true);
        assert_eq!(field.len(), 1);
        assert_eq!(field[&Metric::Fcp].p75, 1500.0);
        assert!(parse_crux(&json!({}), false).is_empty());
        assert_eq!(crux_metrics(false).len(), 5);
        assert_eq!(crux_metrics(true).len(), 4);
    }

    // ── `test_official_threshold_boundaries` ────────────────────────────────────────────

    #[test]
    fn official_threshold_boundaries_are_inclusive() {
        for (metric, value, want) in [
            (Metric::Lcp, 2500.0, Verdict::Good),
            (Metric::Lcp, 2500.1, Verdict::NeedsImprovement),
            (Metric::Lcp, 4000.0, Verdict::NeedsImprovement),
            (Metric::Lcp, 4000.1, Verdict::Poor),
            (Metric::Inp, 200.0, Verdict::Good),
            (Metric::Inp, 201.0, Verdict::NeedsImprovement),
            (Metric::Inp, 500.0, Verdict::NeedsImprovement),
            (Metric::Inp, 501.0, Verdict::Poor),
            (Metric::Cls, 0.1, Verdict::Good),
            (Metric::Cls, 0.1000001, Verdict::NeedsImprovement),
            (Metric::Cls, 0.25, Verdict::NeedsImprovement),
            (Metric::Cls, 0.2500001, Verdict::Poor),
            (Metric::Ttfb, 800.0, Verdict::Good),
            (Metric::Ttfb, 1800.0, Verdict::NeedsImprovement),
            (Metric::Fcp, 1800.0, Verdict::Good),
            (Metric::Tbt, 200.0, Verdict::Good),
            (Metric::Tbt, 600.0, Verdict::NeedsImprovement),
        ] {
            assert_eq!(verdict(metric, value), want, "{metric} {value}");
        }
        assert_eq!(display(Metric::Lcp, 3120.0), ("3.120".to_string(), "s"));
        assert_eq!(display(Metric::Inp, 213.4), ("213".to_string(), "ms"));
        assert_eq!(display(Metric::Cls, 0.05), ("0.050".to_string(), ""));
    }

    // ── `test_psi_url_encoding_and_key`, `test_crux_body_page_origin_and_form_factor` ─────

    #[test]
    fn request_shapes_follow_the_two_apis() {
        assert_eq!(
            psi_request_url("https://example.com/a b/?q=1&x=2", "mobile", None),
            "https://www.googleapis.com/pagespeedonline/v5/runPagespeed?url=https%3A%2F%2Fexample.com%2Fa%20b%2F%3Fq%3D1%26x%3D2&strategy=mobile"
        );
        assert!(
            psi_request_url("https://example.com/", "desktop", Some("k 1"))
                .ends_with("&strategy=desktop&key=k%201")
        );
        assert_eq!(
            crux_request_body(
                &CruxScope::Page("https://example.com/p".into()),
                FormFactor::Phone,
                false
            ),
            json!({"url": "https://example.com/p", "formFactor": "PHONE", "metrics": [
                "largest_contentful_paint", "cumulative_layout_shift", "interaction_to_next_paint",
                "experimental_time_to_first_byte", "first_contentful_paint"]})
        );
        let origin = crux_request_body(
            &CruxScope::Origin("https://example.com".into()),
            FormFactor::Desktop,
            false,
        );
        assert_eq!(origin["origin"], "https://example.com");
        assert!(origin.get("url").is_none());
        assert_eq!(origin["formFactor"], "DESKTOP");
    }

    // ── `test_query_crux_origin_target`, `test_crux_skipped_without_key`, `test_429_quota_hint`,
    //     `test_crux_404_no_data_is_note_not_error`, `test_exit_matrix` ────────────────────

    #[test]
    fn failures_are_classified_as_the_source_does() {
        assert_eq!(ApiFailure::of(429), Some(ApiFailure::Quota));
        assert_eq!(ApiFailure::of(403), Some(ApiFailure::Quota));
        assert!(ApiFailure::of(429).unwrap().hint().contains("key"));
        assert_eq!(ApiFailure::of(404), Some(ApiFailure::NoData));
        assert!(ApiFailure::of(404)
            .unwrap()
            .hint()
            .contains("no field data"));
        assert_eq!(ApiFailure::of(500), Some(ApiFailure::Status(500)));
        assert_eq!(ApiFailure::of(200), None);
    }

    #[test]
    fn the_outcome_follows_the_core_three_in_the_field() {
        let mut field = Field::new();
        let mut lab = Lab::new();
        // nothing from either source: no data
        assert_eq!(outcome(&field, &lab), Outcome::NoData);
        // lab only: never a failure
        lab.insert(
            Metric::Lcp,
            LabValue {
                canonical: 5000.0,
                verdict: Verdict::Poor,
                score: None,
            },
        );
        assert_eq!(outcome(&field, &lab), Outcome::Pass);
        // a poor reference metric is not a failure
        field.insert(
            Metric::Ttfb,
            FieldValue {
                p75: 2500.0,
                category: None,
            },
        );
        assert_eq!(outcome(&field, &lab), Outcome::Pass);
        // a poor INP is
        field.insert(
            Metric::Inp,
            FieldValue {
                p75: 600.0,
                category: Some("SLOW".into()),
            },
        );
        assert_eq!(outcome(&field, &lab), Outcome::Fail(vec![Metric::Inp]));
        field.insert(
            Metric::Cls,
            FieldValue {
                p75: 0.4,
                category: None,
            },
        );
        assert_eq!(core_poor(&field), vec![Metric::Inp, Metric::Cls]);
    }

    /// A URL with a comma stays one cell (Orca item 782 review).
    #[test]
    fn a_url_with_a_comma_stays_one_cell() {
        assert_eq!(
            csv_field("https://example.test/a"),
            "https://example.test/a"
        );
        assert_eq!(
            csv_field("https://example.test/catalog/a,b"),
            "\"https://example.test/catalog/a,b\""
        );
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
        let empty = Field::new();
        let none = Lab::new();
        assert_eq!(
            csv_row("https://example.test/catalog/a,b", &empty, &none),
            "\"https://example.test/catalog/a,b\",,,"
        );
    }

    // ── `test_both_sources_merged`, `test_csv_mobile_preference_when_both` ─────────────

    /// The source's `test_both_sources_merged`: both APIs are read, the field takes PSI's
    /// page-level value first and CrUX fills the gaps, and the label is `psi+crux`.
    #[test]
    fn both_sources_merge_with_psi_first_and_crux_filling_the_gaps() {
        let mut psi = Field::new();
        psi.insert(
            Metric::Lcp,
            FieldValue {
                p75: 1400.0,
                category: Some("FAST".into()),
            },
        );
        let mut crux = Field::new();
        crux.insert(
            Metric::Lcp,
            FieldValue {
                p75: 9999.0,
                category: None,
            },
        );
        crux.insert(
            Metric::Cls,
            FieldValue {
                p75: 0.05,
                category: None,
            },
        );
        let merged = merge_field(&psi, &crux);
        // CrUX's LCP does not override PSI's
        assert_eq!(merged[&Metric::Lcp].0.p75, 1400.0);
        assert_eq!(merged[&Metric::Lcp].1, Source::Psi);
        // a metric PSI did not report comes from CrUX
        assert_eq!(merged[&Metric::Cls].0.p75, 0.05);
        assert_eq!(merged[&Metric::Cls].1, Source::Crux);
        assert_eq!(source_label(&merged), "psi+crux");
        assert_eq!(source_label(&merge_field(&psi, &Field::new())), "psi");
        assert_eq!(source_label(&merge_field(&Field::new(), &crux)), "crux");
        assert_eq!(source_label(&merge_field(&Field::new(), &Field::new())), "");
        assert_eq!(Source::Crux.to_string(), "crux");
    }

    /// The source's `test_csv_mobile_preference_when_both`: a URL collected under both
    /// strategies keeps one row, the mobile one, in first-seen order.
    #[test]
    fn the_csv_keeps_one_row_per_url_and_prefers_the_mobile_values() {
        let mut mobile = Field::new();
        mobile.insert(
            Metric::Lcp,
            FieldValue {
                p75: 1200.0,
                category: None,
            },
        );
        mobile.insert(
            Metric::Cls,
            FieldValue {
                p75: 0.05,
                category: None,
            },
        );
        let mut desktop = Field::new();
        desktop.insert(
            Metric::Lcp,
            FieldValue {
                p75: 3000.0,
                category: None,
            },
        );
        let mut lab = Lab::new();
        lab.insert(
            Metric::Fcp,
            LabValue {
                canonical: 800.0,
                verdict: Verdict::Good,
                score: None,
            },
        );
        let rows = [
            Collected {
                url: "https://a.example.com/",
                strategy: Strategy::Desktop,
                field: &desktop,
                lab: &lab,
            },
            Collected {
                url: "https://b.example.com/",
                strategy: Strategy::Mobile,
                field: &mobile,
                lab: &lab,
            },
            Collected {
                url: "https://a.example.com/",
                strategy: Strategy::Mobile,
                field: &mobile,
                lab: &lab,
            },
        ];
        assert_eq!(
            cwv_csv(&rows),
            vec![
                "URL,LCP,CLS,DCL".to_string(),
                "https://a.example.com/,1.200,0.050,0.800".to_string(),
                "https://b.example.com/,1.200,0.050,0.800".to_string(),
            ]
        );
        // a URL seen under desktop only keeps its desktop values; the header is always written
        let empty = Field::new();
        let none = Lab::new();
        assert_eq!(
            cwv_csv(&[Collected {
                url: "https://example.com/nodata",
                strategy: Strategy::Mobile,
                field: &empty,
                lab: &none
            }]),
            vec![
                "URL,LCP,CLS,DCL".to_string(),
                "https://example.com/nodata,,,".to_string()
            ]
        );
    }

    // ── `test_csv_values_boundary_and_units`, `test_csv_header_and_blank_cells` ───────────

    #[test]
    fn csv_rows_carry_field_lcp_and_cls_and_lab_fcp() {
        let mut field = Field::new();
        let mut lab = Lab::new();
        assert_eq!(
            csv_row("https://example.com/", &field, &lab),
            "https://example.com/,,,"
        );
        field.insert(
            Metric::Lcp,
            FieldValue {
                p75: 2500.0,
                category: None,
            },
        );
        field.insert(
            Metric::Cls,
            FieldValue {
                p75: 0.1,
                category: None,
            },
        );
        lab.insert(
            Metric::Fcp,
            LabValue {
                canonical: 1800.0,
                verdict: Verdict::Good,
                score: None,
            },
        );
        assert_eq!(
            csv_row("https://example.com/", &field, &lab),
            "https://example.com/,2.500,0.100,1.800"
        );
        let lines = render(&field, &lab);
        assert!(
            lines.contains(&"LCP 2.500 s good (field)".to_string()),
            "{lines:?}"
        );
        assert!(
            lines.contains(&"FCP 1.800 s good (lab)".to_string()),
            "{lines:?}"
        );
    }
}
