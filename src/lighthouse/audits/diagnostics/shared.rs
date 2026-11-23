//! Helpers the diagnostics audits share. Each one encodes a rule of the audit contract: a fact that
//! was not gathered is an error and never a pass; a transfer size with no matching request is
//! estimated the way Lighthouse estimates it; a savings result goes through metricSavings scoring.

use serde_json::Value;

use crate::lighthouse::artifacts::{Artifacts, NetworkRequest, ResourceType};
use crate::lighthouse::audits::best_practices::common::{scored, table};
use crate::lighthouse::config::score_curve;
use crate::lighthouse::lantern::{self, Metrics, WhatIf};
use crate::lighthouse::scoring::{metric_savings_score, quantize_metric_savings};
use crate::lighthouse::{AuditCx, AuditResult};

/// Lower-cases a name and keeps letters and digits, so `bf_cache`, `BFCache` and `bf-cache` match.
fn norm(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// The gap line that names one of `names`, when `gaps` has one.
pub(super) fn named_gap(artifacts: &Artifacts, names: &[&str]) -> Option<String> {
    let wanted: Vec<String> = names.iter().map(|n| norm(n)).collect();
    artifacts
        .gaps
        .iter()
        .find(|gap| {
            let gap = norm(gap);
            wanted.iter().any(|w| gap.contains(w.as_str()))
        })
        .map(|gap| format!("not gathered: {gap}"))
}

/// The reason a fact cannot be used: the whole gather failed, or the fact's list is empty and
/// `gaps` names it. An empty list that `gaps` does not name is real data.
pub(super) fn missing(artifacts: &Artifacts, is_empty: bool, names: &[&str]) -> Option<String> {
    if let Some(error) = &artifacts.error {
        return Some(format!("artifacts were not gathered: {error}"));
    }
    if is_empty {
        named_gap(artifacts, names)
    } else {
        None
    }
}

/// The reason the network analysis behind the RTT figures cannot be used.
pub(super) fn analysis_missing(metrics: &Metrics) -> String {
    match &metrics.error {
        Some(error) => format!("the network analysis is not available: {error}"),
        None => "the network analysis (Lantern) was not computed".to_string(),
    }
}

/// `http://` or `https://`: a request that goes over the network.
pub(super) fn is_http(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

/// The index of the first request for `url`; `None` for an empty URL.
pub(super) fn request_index(requests: &[NetworkRequest], url: &str) -> Option<usize> {
    if url.is_empty() {
        return None;
    }
    requests.iter().position(|r| r.url == url)
}

/// The index of the first document request, the navigation's.
pub(super) fn first_document(requests: &[NetworkRequest]) -> Option<usize> {
    requests
        .iter()
        .position(|r| r.resource_type == ResourceType::Document)
}

/// The requests a request redirected through, starting with `start`, each index once.
pub(super) fn redirect_chain(requests: &[NetworkRequest], start: usize) -> Vec<usize> {
    let mut chain = vec![start];
    let mut at = start;
    loop {
        match requests.get(at).and_then(|r| r.redirect_destination) {
            Some(next) if next < requests.len() && !chain.contains(&next) => {
                chain.push(next);
                at = next;
            }
            _ => return chain,
        }
    }
}

/// The resource kinds whose compression ratio Lighthouse estimates when no request matches.
#[derive(Clone, Copy)]
pub(super) enum Kind {
    Stylesheet,
    Script,
}

impl Kind {
    fn fallback_ratio(self) -> f64 {
        match self {
            // Stylesheets compress extremely well; scripts fairly well (`estimateTransferSize`).
            Self::Stylesheet => 0.2,
            Self::Script => 0.33,
        }
    }

    fn matches(self, resource: ResourceType) -> bool {
        matches!(
            (self, resource),
            (Self::Stylesheet, ResourceType::Stylesheet) | (Self::Script, ResourceType::Script)
        )
    }
}

/// `total` times `ratio`, rounded half up as JavaScript's `Math.round`, never below 0.
pub(super) fn scaled(total: u64, ratio: f64) -> u64 {
    (total as f64 * ratio).round().max(0.0) as u64
}

/// Whether the response body was content-encoded (a `Content-Encoding` other than `identity`).
pub(super) fn is_content_encoded(record: &NetworkRequest) -> bool {
    record.response_headers.iter().any(|(name, value)| {
        let value = value.trim();
        name.eq_ignore_ascii_case("content-encoding")
            && !value.is_empty()
            && !value.eq_ignore_ascii_case("identity")
    })
}

/// `estimateTransferSize`: the bytes a resource used on the wire. Without a request, the content
/// size times the kind's typical compression ratio.
pub(super) fn transfer_size(record: Option<&NetworkRequest>, total: u64, kind: Kind) -> u64 {
    let Some(record) = record else {
        return scaled(total, kind.fallback_ratio());
    };
    if kind.matches(record.resource_type) {
        return record.transfer_size;
    }
    let ratio = if record.resource_size > 0 {
        record.transfer_size as f64 / record.resource_size as f64
    } else {
        1.0
    };
    scaled(total, ratio)
}

/// `estimateCompressedContentSize`: the compressed size of a body of `total` bytes. An
/// unencoded body is its decoded size; an encoded one is its transfer size.
pub(super) fn compressed_size(record: Option<&NetworkRequest>, total: u64, kind: Kind) -> u64 {
    let Some(record) = record else {
        return scaled(total, kind.fallback_ratio());
    };
    let body = if is_content_encoded(record) {
        record.transfer_size
    } else {
        record.resource_size
    };
    if kind.matches(record.resource_type) {
        return body;
    }
    let ratio = if record.resource_size > 0 {
        body as f64 / record.resource_size as f64
    } else {
        1.0
    };
    scaled(total, ratio)
}

/// The simulated savings in ms, `(FCP, LCP)`, of removing `wasted` bytes from the requests that
/// carry them. Inline code has no request and so saves nothing on the network.
pub(super) fn simulated_savings(cx: &AuditCx<'_>, wasted: &[(Option<usize>, u64)]) -> (f64, f64) {
    let change = WhatIf {
        wasted_bytes: wasted
            .iter()
            .filter_map(|&(request, bytes)| request.map(|i| (i, bytes)))
            .collect(),
        ..WhatIf::default()
    };
    let savings = lantern::savings(cx.artifacts, cx.settings, &change);
    (savings.fcp_ms, savings.lcp_ms)
}

/// Sets the metric savings and the score of a metricSavings audit: the savings are quantised, and
/// the score is `metric_savings_score` of whether the audit passed and those savings.
pub(super) fn finish_savings(
    mut out: AuditResult,
    passed: bool,
    savings: &[(&'static str, f64)],
) -> AuditResult {
    let quantized = quantize_metric_savings(savings);
    let raw = metric_savings_score(passed, &quantized);
    out.metric_savings = quantized;
    scored(out, raw)
}

/// Lighthouse's opportunity details: a table with the savings in ms and bytes.
pub(super) fn opportunity(
    headings: &[(&str, &str, &str)],
    items: Vec<Value>,
    saving_ms: f64,
    saving_bytes: Option<u64>,
    sorted_by: &str,
) -> Value {
    let mut details = table(headings, items);
    details["type"] = Value::from("opportunity");
    details["overallSavingsMs"] = Value::from(saving_ms);
    if let Some(bytes) = saving_bytes {
        details["overallSavingsBytes"] = Value::from(bytes);
    }
    details["sortedBy"] = Value::from(vec![sorted_by]);
    details
}

/// `bytes` as KiB with one decimal, without the unit.
pub(super) fn kib_number(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / 1024.0)
}

/// `Util.truncate`: at most `limit` characters, the last of them `suffix` when the text is cut.
pub(super) fn truncate(text: &str, limit: usize, suffix: &str) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let keep = limit.saturating_sub(suffix.chars().count());
    let head: String = text.chars().take(keep).collect();
    format!("{head}{suffix}")
}

/// A `data:` URL shortened to 100 characters, as Lighthouse shows it; other URLs as they are.
pub(super) fn elide_data_uri(url: &str) -> String {
    if url.starts_with("data:") {
        truncate(url, 100, "…")
    } else {
        url.to_string()
    }
}

/// The `(p10, median)` control points of an audit on the score curve for the run's form factor.
pub(super) fn curve(cx: &AuditCx<'_>, audit_id: &str) -> Result<(f64, f64), String> {
    score_curve(audit_id, cx.settings.form_factor)
        .ok_or_else(|| format!("no score curve for {audit_id}"))
}
