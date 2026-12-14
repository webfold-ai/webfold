//! The LCP insights: the phases of the largest contentful paint, and whether its image is found and
//! loaded early. Models: `LCPBreakdown.js` and `LCPDiscovery.js`.

use crate::lighthouse::artifacts::facts;
use serde_json::{json, Value};

use super::common::{
    checklist, fact_gap, main_document, run_insight, Category, Insight, Spec, State, Verdict,
};
use crate::lighthouse::artifacts::{LcpElement, NetworkRequest};
use crate::lighthouse::audits::best_practices::common::{list, node, table};
use crate::lighthouse::{AuditCx, AuditResult};

/// The Web Vitals bound for a good LCP, in milliseconds.
const LCP_GOOD_MS: f64 = 2500.0;

// --- LCP breakdown ---------------------------------------------------------------------------------

const LCP_BREAKDOWN: Spec = Spec {
    id: "lcp-breakdown-insight",
    title: "Largest Contentful Paint phases",
    description: "How the time to the largest content splits into the server response, the load of its image and the render.",
    category: Category::Lcp,
    key: None,
};

pub(super) fn lcp_breakdown_insight(cx: &AuditCx<'_>) -> AuditResult {
    run_insight(&LCP_BREAKDOWN, cx, judge_lcp_breakdown)
}

fn judge_lcp_breakdown(cx: &AuditCx<'_>) -> Verdict {
    // The simulated largest contentful paint decides, never the host's observed one.
    let Some(lcp_ms) = cx
        .metrics
        .largest_contentful_paint
        .as_ref()
        .map(|m| m.value)
    else {
        return Verdict::NotApplicable;
    };
    let Some(lcp) = cx.artifacts.trace_elements.lcp.as_ref() else {
        return Verdict::Error("the largest contentful paint element was not gathered".to_string());
    };
    if let Some(v) = fact_gap(cx, &[facts::TTFB, facts::SUBRESOURCE_TIMING]) {
        return v;
    }
    let Some(doc) = main_document(cx) else {
        return Verdict::Error("the main document request was not gathered".to_string());
    };
    let response_ms = cx.artifacts.network_requests[doc].response_headers_ms;
    let phases = match phases(cx, lcp, response_ms, lcp_ms) {
        Ok(phases) => phases,
        Err(reason) => return Verdict::Error(reason),
    };
    let state = if lcp_ms <= LCP_GOOD_MS {
        State::Informative
    } else {
        State::Fail
    };
    let items: Vec<Value> = phases
        .iter()
        .map(|(label, duration)| json!({"label": label, "duration": duration}))
        .collect();
    let subparts = table(
        &[("label", "text", "Phase"), ("duration", "ms", "Duration")],
        items,
    );
    Verdict::Judged(Insight {
        details: list(vec![subparts, node(&lcp.selector, &lcp.snippet)]),
        ..Insight::plain(state, Value::Null)
    })
}

/// The phases of the LCP: time to first byte, then for an image its load delay and load duration,
/// then the render delay. Each is `(label, ms)`.
fn phases(
    cx: &AuditCx<'_>,
    lcp: &LcpElement,
    response_ms: f64,
    lcp_ms: f64,
) -> Result<Vec<(&'static str, f64)>, String> {
    let mut out = vec![("Time to first byte", response_ms)];
    if lcp.kind == "image" {
        let index = lcp
            .request
            .ok_or_else(|| "the LCP image request was not gathered".to_string())?;
        let request: &NetworkRequest = cx
            .artifacts
            .network_requests
            .get(index)
            .ok_or_else(|| "the LCP image request was not gathered".to_string())?;
        out.push(("Load delay", request.start_ms - response_ms));
        out.push(("Load duration", request.end_ms - request.start_ms));
        out.push(("Render delay", lcp_ms - request.end_ms));
    } else {
        out.push(("Render delay", lcp_ms - response_ms));
    }
    Ok(out)
}

// --- LCP discovery ---------------------------------------------------------------------------------

const LCP_DISCOVERY: Spec = Spec {
    id: "lcp-discovery-insight",
    title: "Largest image discovery",
    description: "The image that is the largest content should be found early, load eagerly and carry a high priority hint.",
    category: Category::Lcp,
    key: Some("LCP"),
};

pub(super) fn lcp_discovery_insight(cx: &AuditCx<'_>) -> AuditResult {
    run_insight(&LCP_DISCOVERY, cx, judge_lcp_discovery)
}

fn judge_lcp_discovery(cx: &AuditCx<'_>) -> Verdict {
    if cx.metrics.largest_contentful_paint.is_none() {
        return Verdict::NotApplicable;
    }
    let Some(lcp) = cx.artifacts.trace_elements.lcp.as_ref() else {
        return Verdict::Error("the largest contentful paint element was not gathered".to_string());
    };
    if lcp.kind != "image" {
        // A text element has no image request, so the checklist does not apply.
        return Verdict::NotApplicable;
    }
    let Some(index) = lcp.request else {
        return Verdict::Error("the LCP image request was not gathered".to_string());
    };
    if index >= cx.artifacts.network_requests.len() {
        return Verdict::Error("the LCP image request was not gathered".to_string());
    }
    if let Some(v) = fact_gap(cx, &[facts::SUBRESOURCE_TIMING]) {
        return v;
    }
    if main_document(cx).is_none() {
        return Verdict::Error("the main document request was not gathered".to_string());
    }
    let discoverable = lcp.discoverable_in_html;
    let eager = !lcp.lazy_loaded;
    let hinted = lcp.fetch_priority_high;
    let state = if discoverable && eager && hinted {
        State::Pass
    } else {
        State::Fail
    };
    let items = checklist(&[
        (
            "requestDiscoverable",
            "Image is in the initial HTML",
            discoverable,
        ),
        ("eagerlyLoaded", "Image is not lazy-loaded", eager),
        ("priorityHinted", "Image has a high fetch priority", hinted),
    ]);
    Verdict::Judged(Insight {
        details: list(vec![items, node(&lcp.selector, &lcp.snippet)]),
        ..Insight::plain(state, Value::Null)
    })
}
