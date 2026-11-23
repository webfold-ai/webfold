//! The network and page-load audits: `network-requests`, `network-rtt`, `network-server-latency`,
//! `resource-summary` and `diagnostics`. Their figures come from `Artifacts::network_requests`,
//! `Artifacts::main_thread_tasks` and the network analysis in `Metrics`.

use serde_json::{json, Map, Value};

use crate::lighthouse::artifacts::{NetworkRequest, ResourceType};
use crate::lighthouse::audits::best_practices::common::{
    base, error, not_applicable, scored, table,
};
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

use super::shared::{analysis_missing, elide_data_uri, first_document, is_http, missing};

const REQUEST_NAMES: &[&str] = &["network_requests", "DevtoolsLog"];

/// `network-requests`: every request of the load, with its timing, size and initiator.
pub(super) fn network_requests(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "network-requests",
        ScoreDisplayMode::Informative,
        "Network requests",
        "Every request the page made, with its timing, size and initiator.",
    );
    let requests = &cx.artifacts.network_requests;
    if let Some(reason) = missing(cx.artifacts, requests.is_empty(), REQUEST_NAMES) {
        return error(out, reason);
    }
    let rows: Vec<Value> = requests
        .iter()
        .map(|r| {
            json!({
                "url": elide_data_uri(&r.url),
                "protocol": r.protocol,
                "networkRequestTime": r.start_ms,
                "networkEndTime": r.end_ms,
                "transferSize": r.transfer_size,
                "resourceSize": r.resource_size,
                "statusCode": r.status,
                "mimeType": r.mime_type,
                "resourceType": r.resource_type.as_str(),
                "entity": r.entity,
            })
        })
        .collect();
    let initiators: Vec<Value> = requests
        .iter()
        .filter_map(|r| {
            let index = r.initiator?;
            let initiator = requests.get(index)?;
            Some(json!({
                "type": r.initiator_type,
                "url": elide_data_uri(&initiator.url),
            }))
        })
        .collect();
    let mut details = table(
        &[
            ("url", "url", "URL"),
            ("protocol", "text", "Protocol"),
            ("networkRequestTime", "ms", "Request start"),
            ("networkEndTime", "ms", "Request end"),
            ("transferSize", "bytes", "Transfer size"),
            ("resourceSize", "bytes", "Resource size"),
            ("statusCode", "text", "Status code"),
            ("mimeType", "text", "MIME type"),
            ("resourceType", "text", "Resource type"),
        ],
        rows,
    );
    details["debugData"] = json!({"type": "debugdata", "initiators": initiators});
    out.details = Some(details);
    scored(out, 1.0)
}

/// The round-trip time to each origin the network analysis reports, as a table sorted by RTT.
/// Not applicable with no requests.
pub(super) fn network_rtt(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "network-rtt",
        ScoreDisplayMode::Informative,
        "Network round-trip times",
        "Round-trip time to each origin the page used. A high value suggests a server closer to \
         the user would help.",
    );
    let requests = &cx.artifacts.network_requests;
    if let Some(reason) = missing(cx.artifacts, requests.is_empty(), REQUEST_NAMES) {
        return error(out, reason);
    }
    if requests.is_empty() {
        return not_applicable(out);
    }
    let base_rtt = match cx.metrics.rtt_ms {
        Some(rtt) if rtt.is_finite() => rtt,
        _ => return error(out, analysis_missing(cx.metrics)),
    };
    let mut rows: Vec<(String, f64)> = cx
        .metrics
        .additional_rtt_by_origin
        .iter()
        .filter(|(origin, _)| origin.starts_with("http"))
        .map(|(origin, extra)| (origin.clone(), extra + base_rtt))
        .collect();
    let max_rtt = rows
        .iter()
        .filter(|(_, rtt)| rtt.is_finite())
        .fold(0.0_f64, |max, &(_, rtt)| max.max(rtt));
    rows.sort_by(|a, b| b.1.total_cmp(&a.1));
    let items: Vec<Value> = rows
        .iter()
        .map(|(origin, rtt)| json!({"origin": origin, "rtt": rtt}))
        .collect();
    out.numeric_value = Some(max_rtt);
    out.numeric_unit = Some("millisecond");
    out.display_value = Some(format!("{max_rtt:.0} ms"));
    let mut details = table(
        &[
            ("origin", "text", "Origin"),
            ("rtt", "ms", "Round-trip time"),
        ],
        items,
    );
    details["sortedBy"] = json!(["rtt"]);
    out.details = Some(details);
    out.modelled = true;
    scored(out, 1.0)
}

/// The slowest server response of each origin the network analysis reports.
pub(super) fn network_server_latency(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "network-server-latency",
        ScoreDisplayMode::Informative,
        "Server response latency",
        "Time each origin took to answer its requests. A high value points at a slow server.",
    );
    let requests = &cx.artifacts.network_requests;
    if let Some(reason) = missing(cx.artifacts, requests.is_empty(), REQUEST_NAMES) {
        return error(out, reason);
    }
    if requests.is_empty() {
        return not_applicable(out);
    }
    if cx.metrics.rtt_ms.is_none() {
        return error(out, analysis_missing(cx.metrics));
    }
    let mut rows: Vec<(String, f64)> = cx
        .metrics
        .server_response_time_by_origin
        .iter()
        .filter(|(origin, _)| origin.starts_with("http"))
        .cloned()
        .collect();
    let max_latency = rows.iter().map(|&(_, ms)| ms).fold(0.0_f64, f64::max);
    rows.sort_by(|a, b| b.1.total_cmp(&a.1));
    let items: Vec<Value> = rows
        .iter()
        .map(|(origin, ms)| json!({"origin": origin, "serverResponseTime": ms}))
        .collect();
    out.numeric_value = Some(max_latency);
    out.numeric_unit = Some("millisecond");
    out.display_value = Some(format!("{max_latency:.0} ms"));
    let mut details = table(
        &[
            ("origin", "text", "Origin"),
            ("serverResponseTime", "ms", "Server response time"),
        ],
        items,
    );
    details["sortedBy"] = json!(["serverResponseTime"]);
    out.details = Some(details);
    out.modelled = true;
    scored(out, 1.0)
}

/// The label and the key of each row of the resource summary, in Lighthouse's order. The
/// `total` row sorts with the others by size; `third-party` always comes last.
const SUMMARY_ROWS: &[(&str, &str)] = &[
    ("stylesheet", "Stylesheets"),
    ("image", "Images"),
    ("media", "Media"),
    ("font", "Fonts"),
    ("script", "Scripts"),
    ("document", "Documents"),
    ("other", "Other"),
    ("total", "Total"),
    ("third-party", "Third-party"),
];

#[derive(Default, Clone, Copy)]
struct Tally {
    count: u64,
    transfer: u64,
}

/// The summary row key of a request, as Lighthouse groups them.
fn summary_key(resource: ResourceType) -> &'static str {
    match resource {
        ResourceType::Stylesheet => "stylesheet",
        ResourceType::Image => "image",
        ResourceType::Media => "media",
        ResourceType::Font => "font",
        ResourceType::Script => "script",
        ResourceType::Document => "document",
        _ => "other",
    }
}

/// Tallies the network requests by resource type, skipping favicons and non-network URLs.
fn tally(requests: &[NetworkRequest]) -> Vec<(&'static str, Tally)> {
    let mut tallies: Vec<(&'static str, Tally)> = SUMMARY_ROWS
        .iter()
        .map(|&(key, _)| (key, Tally::default()))
        .collect();
    let mut add = |key: &str, transfer: u64| {
        if let Some((_, t)) = tallies.iter_mut().find(|(k, _)| *k == key) {
            t.count += 1;
            t.transfer += transfer;
        }
    };
    for r in requests {
        if r.resource_type == ResourceType::Other && r.url.ends_with("/favicon.ico") {
            continue;
        }
        if !is_http(&r.url) {
            continue;
        }
        add(summary_key(r.resource_type), r.transfer_size);
        add("total", r.transfer_size);
        if !r.first_party {
            add("third-party", r.transfer_size);
        }
    }
    tallies
}

/// `resource-summary`: requests and transfer size by resource type. Informative, with no score.
pub(super) fn resource_summary(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "resource-summary",
        ScoreDisplayMode::Informative,
        "Resource summary",
        "Requests and transfer size grouped by resource type.",
    );
    let requests = &cx.artifacts.network_requests;
    if let Some(reason) = missing(cx.artifacts, requests.is_empty(), REQUEST_NAMES) {
        return error(out, reason);
    }
    let tallies = tally(requests);
    let label_of = |key: &str| {
        SUMMARY_ROWS
            .iter()
            .find(|(k, _)| *k == key)
            .map_or("", |(_, label)| *label)
    };
    let mut rows: Vec<(&'static str, Tally)> = tallies
        .iter()
        .filter(|(key, _)| *key != "third-party")
        .copied()
        .collect();
    rows.sort_by(|a, b| b.1.transfer.cmp(&a.1.transfer));
    if let Some(third) = tallies.iter().find(|(key, _)| *key == "third-party") {
        rows.push(*third);
    }
    let items: Vec<Value> = rows
        .iter()
        .map(|(key, t)| {
            json!({
                "resourceType": key,
                "label": label_of(key),
                "requestCount": t.count,
                "transferSize": t.transfer,
            })
        })
        .collect();
    out.details = Some(table(
        &[
            ("label", "text", "Resource type"),
            ("requestCount", "numeric", "Requests"),
            ("transferSize", "bytes", "Transfer size"),
        ],
        items,
    ));
    // Lighthouse gives this audit no score.
    out.score = None;
    out
}

/// `diagnostics`: counts and totals about the page load, in one debug-data item. Informative.
pub(super) fn diagnostics_summary(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "diagnostics",
        ScoreDisplayMode::Informative,
        "Diagnostics",
        "Counts and totals about the page load.",
    );
    let requests = &cx.artifacts.network_requests;
    if let Some(reason) = missing(cx.artifacts, requests.is_empty(), REQUEST_NAMES) {
        return error(out, reason);
    }
    let tasks = &cx.artifacts.main_thread_tasks;
    let durations: Vec<f64> = tasks.iter().map(|t| t.duration_ms).collect();
    let over = |ms: f64| durations.iter().filter(|&&d| d > ms).count();
    let count_of = |resource: ResourceType| {
        requests
            .iter()
            .filter(|r| r.resource_type == resource)
            .count()
    };
    let Some(rtt) = cx.metrics.rtt_ms.filter(|rtt| rtt.is_finite()) else {
        return error(out, analysis_missing(cx.metrics));
    };
    let Some(throughput) = cx.metrics.throughput_kbps else {
        return error(out, analysis_missing(cx.metrics));
    };
    let Some(document) = first_document(requests) else {
        return error(out, "no main document request was recorded");
    };
    let max_rtt = cx
        .metrics
        .additional_rtt_by_origin
        .iter()
        .map(|&(_, extra)| extra + rtt)
        .reduce(f64::max);
    let max_latency = cx
        .metrics
        .server_response_time_by_origin
        .iter()
        .map(|&(_, ms)| ms)
        .reduce(f64::max);
    let total_bytes: u64 = requests.iter().map(|r| r.transfer_size).sum();
    let mut item = Map::new();
    item.insert("numRequests".to_string(), json!(requests.len()));
    item.insert(
        "numScripts".to_string(),
        json!(count_of(ResourceType::Script)),
    );
    item.insert(
        "numStylesheets".to_string(),
        json!(count_of(ResourceType::Stylesheet)),
    );
    item.insert("numFonts".to_string(), json!(count_of(ResourceType::Font)));
    item.insert("numTasks".to_string(), json!(tasks.len()));
    item.insert("numTasksOver10ms".to_string(), json!(over(10.0)));
    item.insert("numTasksOver25ms".to_string(), json!(over(25.0)));
    item.insert("numTasksOver50ms".to_string(), json!(over(50.0)));
    item.insert("numTasksOver100ms".to_string(), json!(over(100.0)));
    item.insert("numTasksOver500ms".to_string(), json!(over(500.0)));
    item.insert("rtt".to_string(), json!(rtt));
    item.insert("throughputKbps".to_string(), json!(throughput));
    item.insert("maxRtt".to_string(), json!(max_rtt));
    item.insert("maxServerLatency".to_string(), json!(max_latency));
    item.insert("totalByteWeight".to_string(), json!(total_bytes));
    item.insert(
        "totalTaskTime".to_string(),
        json!(durations.iter().sum::<f64>()),
    );
    item.insert(
        "mainDocumentTransferSize".to_string(),
        json!(requests[document].transfer_size),
    );
    out.modelled = true;
    out.details = Some(json!({"type": "debugdata", "items": [Value::Object(item)]}));
    scored(out, 1.0)
}
