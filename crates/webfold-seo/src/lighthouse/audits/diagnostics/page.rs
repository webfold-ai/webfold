//! The page-level audits: `server-response-time`, `redirects`, `bf-cache` and `user-timings`.

use serde_json::{json, Value};

use crate::lighthouse::artifacts::{BfCacheFailure, Fact};
use crate::lighthouse::audits::best_practices::common::{
    base, error, not_applicable, scored, table,
};
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

use super::shared::{finish_savings, first_document, opportunity, redirect_chain};
use crate::lighthouse::artifacts::facts;
use crate::lighthouse::audits::best_practices::common::{fact_gap, optional_gaps};

/// The main document's server response, in ms, at or under which the response is fast.
const FAST_RESPONSE_MS: f64 = 600.0;
/// The response time Lighthouse says a server should reach; the rest of it is the saving.
const TARGET_RESPONSE_MS: f64 = 100.0;

/// `server-response-time`: the main document's server response. Fast at 600 ms or less; the saving
/// is the time above 100 ms.
pub(super) fn server_response_time(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "server-response-time",
        ScoreDisplayMode::MetricSavings,
        "Initial server response time",
        "The main document should answer quickly, because every other request waits for it.",
    );
    let requests = &cx.artifacts.network_requests;
    if let Some(reason) = fact_gap(cx.artifacts, &[facts::TTFB]) {
        return error(out, reason);
    }
    let Some(document) = first_document(requests) else {
        return error(out, "no main document request was recorded");
    };
    let last = redirect_chain(requests, document)
        .last()
        .copied()
        .unwrap_or(document);
    let request = &requests[last];
    let Some(response) = request.server_response_ms else {
        return error(
            out,
            "not gathered: the server response time of the main document was not measured",
        );
    };
    let saving = (response - TARGET_RESPONSE_MS).max(0.0);
    out.numeric_value = Some(response);
    out.numeric_unit = Some("millisecond");
    out.display_value = Some(format!("Root document took {response:.0} ms"));
    out.details = Some(opportunity(
        &[
            ("url", "url", "URL"),
            ("responseTime", "timespanMs", "Server response time"),
        ],
        vec![json!({"url": request.url, "responseTime": response})],
        saving,
        None,
        "responseTime",
    ));
    finish_savings(
        out,
        response < FAST_RESPONSE_MS,
        &[("FCP", saving), ("LCP", saving)],
    )
}

/// `redirects`: the time the navigation spent on redirects. Each redirect costs the time from its
/// request to the next one.
pub(super) fn redirects(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "redirects",
        ScoreDisplayMode::MetricSavings,
        "Redirects on the main document",
        "Each redirect in the navigation adds a round trip before the page can load.",
    );
    let requests = &cx.artifacts.network_requests;
    if let Some(reason) = fact_gap(cx.artifacts, &[facts::REDIRECT_TIMING]) {
        return error(out, reason);
    }
    let Some(document) = first_document(requests) else {
        return error(out, "no navigation requests found");
    };
    let chain = redirect_chain(requests, document);
    let mut rows: Vec<Value> = Vec::new();
    let mut total = 0.0;
    for pair in chain.windows(2) {
        let (from, to) = (&requests[pair[0]], &requests[pair[1]]);
        let wasted = to.start_ms - from.start_ms;
        total += wasted;
        rows.push(json!({"url": from.url, "wastedMs": wasted}));
    }
    out.numeric_value = Some(total);
    out.numeric_unit = Some("millisecond");
    out.display_value = (total > 0.0).then(|| format!("Redirects cost {total:.0} ms"));
    out.warnings.push(
        "The delay is the observed gap between request starts: the simulated start times are not \
         exposed by the metrics."
            .to_string(),
    );
    out.details = Some(opportunity(
        &[
            ("url", "url", "URL"),
            ("wastedMs", "timespanMs", "Time spent"),
        ],
        rows.clone(),
        total,
        None,
        "wastedMs",
    ));
    let passed = rows.is_empty();
    finish_savings(out, passed, &[("FCP", total), ("LCP", total)])
}

/// The label of a failure type, in the order Lighthouse lists them.
fn failure_type(kind: &str) -> (u8, &'static str) {
    match kind {
        "PageSupportNeeded" => (0, "Actionable"),
        "SupportPending" => (1, "Pending browser support"),
        "Circumstantial" => (2, "Not actionable"),
        _ => (3, "Other"),
    }
}

/// `bf-cache`: pages that block back/forward cache restores fail. Binary.
pub(super) fn bf_cache(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "bf-cache",
        ScoreDisplayMode::Binary,
        "Back/forward cache restores",
        "Pages that block back/forward cache restores make back and forward navigation slower.",
    );
    let failures: &[BfCacheFailure] = &cx.artifacts.bf_cache_failures;
    // Unload handlers always decide the verdict. An open connection blocks restore only while a
    // request is still in flight at the load event, so the connection fact is needed only then.
    let requests = &cx.artifacts.network_requests;
    // The page is settled when every request finished by its load event; without a load time the
    // connection fact cannot be ruled out.
    let settled = cx
        .artifacts
        .observed
        .load_ms
        .is_some_and(|load| requests.iter().all(|r| r.end_ms <= load));
    let needs: Vec<Fact> = if settled {
        vec![facts::BF_UNLOAD]
    } else {
        vec![facts::BF_UNLOAD, facts::BF_BLOCKERS]
    };
    if !failures.is_empty() {
        // An observed failure decides the verdict on its own; a missing fact only qualifies it.
        out.warnings.extend(optional_gaps(cx.artifacts, &needs));
    } else {
        if let Some(reason) = fact_gap(cx.artifacts, &needs) {
            return error(out, reason);
        }
        return scored(out, 1.0);
    }
    let mut ordered: Vec<&BfCacheFailure> = failures.iter().collect();
    ordered.sort_by_key(|f| failure_type(f.kind).0);
    let items: Vec<Value> = ordered
        .iter()
        .map(|f| {
            json!({
                "reason": f.reason,
                "failureType": failure_type(f.kind).1,
                "explanation": f.explanation,
            })
        })
        .collect();
    let count = items.len();
    out.display_value = Some(if count == 1 {
        "1 failure reason".to_string()
    } else {
        format!("{count} failure reasons")
    });
    out.details = Some(table(
        &[
            ("reason", "text", "Failure reason"),
            ("failureType", "text", "Failure type"),
            ("explanation", "text", "Explanation"),
        ],
        items,
    ));
    scored(out, 0.0)
}

/// `user-timings`: the marks and measures the page recorded with the User Timing API. Not
/// applicable when there are none. Entries named `goog_*` are left out, as Lighthouse does.
pub(super) fn user_timings(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "user-timings",
        ScoreDisplayMode::Informative,
        "User timing marks and measures",
        "Marks and measures the page recorded with the User Timing API.",
    );
    let timings = &cx.artifacts.user_timings;
    if let Some(reason) = fact_gap(cx.artifacts, &[facts::USER_TIMINGS]) {
        return error(out, reason);
    }
    let mut rows: Vec<_> = timings
        .iter()
        .filter(|t| !t.name.starts_with("goog_"))
        .collect();
    if rows.is_empty() {
        return not_applicable(out);
    }
    // Measures first, then marks; each group by start time.
    rows.sort_by(|a, b| {
        (a.kind == "mark")
            .cmp(&(b.kind == "mark"))
            .then_with(|| a.start_ms.total_cmp(&b.start_ms))
    });
    let count = rows.len();
    let items: Vec<Value> = rows
        .iter()
        .map(|t| {
            let is_mark = t.kind == "mark";
            json!({
                "name": t.name,
                "timingType": if is_mark { "Mark" } else { "Measure" },
                "startTime": t.start_ms,
                "duration": if is_mark { Value::Null } else { Value::from(t.duration_ms) },
            })
        })
        .collect();
    out.display_value = Some(if count == 1 {
        "1 user timing".to_string()
    } else {
        format!("{count} user timings")
    });
    out.details = Some(table(
        &[
            ("name", "text", "Name"),
            ("timingType", "text", "Type"),
            ("startTime", "ms", "Start time"),
            ("duration", "ms", "Duration"),
        ],
        items,
    ));
    scored(out, 1.0)
}
