//! Network facts for the simulation, and the network analyser that estimates RTT, server response
//! time and throughput from them, the way Lantern's `NetworkAnalyzer` does.
//!
//! Webfold records no connect, TLS or send timestamps, so the source's connection-timing and
//! send-start estimators have no input and do not run. The response-time estimator takes the
//! request start as the send end. Connection reuse is the measured `connection_reused` flag; the
//! source only trusts that flag when connection ids distinguish the connections, which webfold does
//! not record, so the coarse per-origin estimate is used only where the source forces it (the
//! connection pool).

use std::collections::BTreeMap;

use url::Url;

use crate::lighthouse::artifacts::{NetworkRequest, Priority, ResourceType};

/// Bytes in the initial congestion window (10 segments of 1460 bytes, rounded down as Lantern does
/// for its download-based estimate).
const INITIAL_CWD_BYTES: f64 = 14.0 * 1024.0;
/// Estimates from the coarse estimators are scaled by this factor.
const COARSE_ESTIMATE_MULTIPLIER: f64 = 0.3;
/// Downloads needing more doublings than this are too long to estimate an RTT from.
const MAX_DOWNLOAD_DOUBLINGS: f64 = 5.0;
const MIN_HEADERS_RTT_MS: f64 = 3.0;
const DEFAULT_SERVER_RESPONSE_SHARE: f64 = 0.4;
const DOCUMENT_SERVER_RESPONSE_SHARE: f64 = 0.9;
const NON_NETWORK_SCHEMES: [&str; 6] = [
    "blob",
    "data",
    "intent",
    "file",
    "filesystem",
    "chrome-extension",
];

/// The kind of resource, as the simulation distinguishes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Resource {
    Document,
    Stylesheet,
    Script,
    Image,
    Font,
    Media,
    Xhr,
    Fetch,
    Manifest,
    Other,
}

impl From<&ResourceType> for Resource {
    fn from(value: &ResourceType) -> Self {
        match value {
            ResourceType::Document => Self::Document,
            ResourceType::Stylesheet => Self::Stylesheet,
            ResourceType::Script => Self::Script,
            ResourceType::Image => Self::Image,
            ResourceType::Font => Self::Font,
            ResourceType::Media => Self::Media,
            ResourceType::Xhr => Self::Xhr,
            ResourceType::Fetch => Self::Fetch,
            ResourceType::Manifest => Self::Manifest,
            ResourceType::Other => Self::Other,
        }
    }
}

/// A request's priority, as the simulation's start penalties use it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Level {
    VeryLow,
    Low,
    Medium,
    High,
    VeryHigh,
}

impl From<&Priority> for Level {
    fn from(value: &Priority) -> Self {
        match value {
            Priority::VeryLow => Self::VeryLow,
            Priority::Low => Self::Low,
            Priority::Medium => Self::Medium,
            Priority::High => Self::High,
            Priority::VeryHigh => Self::VeryHigh,
        }
    }
}

/// One observed request, with what the simulation needs, in milliseconds and bytes.
///
/// `id` is the index in `Artifacts::network_requests`. `transfer_size`, `deferred` and `removed`
/// are changed only on a copy, by a what-if.
#[derive(Debug, Clone)]
pub(super) struct Record {
    pub id: usize,
    pub url: String,
    /// `scheme://host[:port]`, or the raw URL when it does not parse.
    pub origin: String,
    pub scheme: String,
    /// Host and port, the key of the DNS cache.
    pub host: String,
    /// Lowercased protocol: `http/1.1`, `h2`, `h3`, or empty when unknown.
    pub protocol: String,
    pub resource: Resource,
    pub priority: Level,
    pub transfer_size: f64,
    pub resource_size: f64,
    pub start: f64,
    /// Time the response headers ended, on the same clock as `start`.
    pub headers_end: f64,
    pub end: f64,
    pub server_response: Option<f64>,
    pub connection_reused: bool,
    pub from_cache: bool,
    pub failed: bool,
    pub status: u16,
    pub initiator: Option<usize>,
    pub redirect_to: Option<usize>,
    pub render_blocking: bool,
    /// The request was started by a script.
    pub from_script: bool,
    pub video: bool,
    pub data: bool,
    pub deferred: bool,
    pub removed: bool,
}

impl Record {
    fn new(id: usize, request: &NetworkRequest) -> Self {
        let parsed = Url::parse(&request.url).ok();
        let (origin, scheme, host) = match &parsed {
            Some(url) => (
                url.origin().ascii_serialization(),
                url.scheme().to_string(),
                host_and_port(url),
            ),
            None => (request.url.clone(), String::new(), String::new()),
        };
        Self {
            id,
            url: request.url.clone(),
            origin,
            host,
            data: scheme == "data" || request.url.starts_with("data:"),
            scheme,
            protocol: request
                .protocol
                .clone()
                .unwrap_or_default()
                .to_ascii_lowercase(),
            resource: Resource::from(&request.resource_type),
            priority: Level::from(&request.priority),
            transfer_size: request.transfer_size as f64,
            resource_size: request.resource_size as f64,
            start: request.start_ms,
            headers_end: request.response_headers_ms,
            end: request.end_ms,
            server_response: request.server_response_ms,
            connection_reused: request.connection_reused,
            from_cache: request.from_cache,
            failed: request.failed,
            status: request.status,
            initiator: request.initiator,
            redirect_to: request.redirect_destination,
            render_blocking: request.render_blocking,
            from_script: request.initiator_type == "script",
            video: request
                .mime_type
                .as_deref()
                .is_some_and(|mime| mime.starts_with("video")),
            deferred: false,
            removed: false,
        }
    }

    /// True when the request becomes a node of the page graph.
    pub(super) fn in_graph(&self) -> bool {
        !self.data && !self.video && !self.removed
    }

    /// Served without a network connection: from the cache or a non-network scheme.
    pub(super) fn connectionless(&self) -> bool {
        self.from_cache || self.non_network()
    }

    pub(super) fn non_network(&self) -> bool {
        NON_NETWORK_SCHEMES.contains(&self.scheme.as_str())
    }

    /// HTTP/2 and HTTP/3 share one connection per origin.
    pub(super) fn multiplexed(&self) -> bool {
        self.protocol == "h2" || self.protocol.starts_with("h3")
    }

    pub(super) fn http3(&self) -> bool {
        self.protocol.starts_with("h3")
    }

    pub(super) fn tls(&self) -> bool {
        matches!(self.scheme.as_str(), "https" | "wss")
    }

    /// Time from the request start to the end of the response headers.
    pub(super) fn headers_offset(&self) -> f64 {
        self.headers_end - self.start
    }

    fn has_headers(&self) -> bool {
        let offset = self.headers_offset();
        offset.is_finite() && offset >= 0.0
    }

    pub(super) fn is_low_priority_image(&self) -> bool {
        self.resource == Resource::Image && matches!(self.priority, Level::Low | Level::VeryLow)
    }
}

fn host_and_port(url: &Url) -> String {
    match (url.host_str(), url.port()) {
        (Some(host), Some(port)) => format!("{host}:{port}"),
        (Some(host), None) => host.to_string(),
        _ => String::new(),
    }
}

/// Every request, as records in index order.
pub(super) fn records_from(requests: &[NetworkRequest]) -> Vec<Record> {
    requests
        .iter()
        .enumerate()
        .map(|(id, request)| Record::new(id, request))
        .collect()
}

/// Min and median of a set of estimates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Summary {
    pub min: f64,
    pub median: f64,
}

pub(super) fn summarize(mut values: Vec<f64>) -> Option<Summary> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(|a, b| a.total_cmp(b));
    let n = values.len();
    let median = if n % 2 == 0 {
        (values[n / 2 - 1] + values[n / 2]) / 2.0
    } else {
        values[(n - 1) / 2]
    };
    Some(Summary {
        min: values[0],
        median,
    })
}

/// Requests grouped by origin, in origin order, skipping extension origins.
pub(super) fn group_by_origin(records: &[&Record]) -> BTreeMap<String, Vec<usize>> {
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, rec) in records.iter().enumerate() {
        if rec.origin.starts_with("chrome-extension:") {
            continue;
        }
        groups.entry(rec.origin.clone()).or_default().push(index);
    }
    groups
}

/// Whether each request reused a connection, estimated from timings alone, as the source does when
/// it cannot trust the flags. Per origin, the earliest-starting request opened a connection; a
/// later request reused one if it started after the first request ended. Multiplexed protocols
/// always reuse.
pub(super) fn coarse_reuse(records: &[&Record]) -> Vec<bool> {
    let mut reused: Vec<bool> = records.iter().map(|r| r.multiplexed()).collect();
    for indices in group_by_origin(records).values() {
        let earliest_reuse = indices
            .iter()
            .map(|&i| records[i].end)
            .fold(f64::INFINITY, f64::min);
        for &i in indices {
            reused[i] = records[i].start >= earliest_reuse || records[i].multiplexed();
        }
        let first = indices.iter().copied().reduce(|a, b| {
            if records[a].start > records[b].start {
                b
            } else {
                a
            }
        });
        if let Some(first) = first {
            reused[first] = false;
        }
    }
    reused
}

/// Round-trip estimates for one request: the download-based and headers-end estimators, each
/// scaled by the coarse multiplier.
fn rtt_estimates(rec: &Record, reused: bool, out: &mut Vec<f64>) {
    if rec.transfer_size == 0.0 || rec.transfer_size.is_nan() {
        return;
    }
    if let Some(value) = download_rtt(rec, reused) {
        out.push(value * COARSE_ESTIMATE_MULTIPLIER);
    }
    if let Some(value) = headers_rtt(rec, reused) {
        out.push(value * COARSE_ESTIMATE_MULTIPLIER);
    }
}

fn download_rtt(rec: &Record, reused: bool) -> Option<f64> {
    if reused || rec.transfer_size <= INITIAL_CWD_BYTES || !rec.has_headers() {
        return None;
    }
    let after_first_byte = (rec.end - rec.start) - rec.headers_offset();
    let doublings = (rec.transfer_size / INITIAL_CWD_BYTES).log2();
    if doublings > MAX_DOWNLOAD_DOUBLINGS {
        return None;
    }
    Some(after_first_byte / doublings)
}

fn headers_rtt(rec: &Record, reused: bool) -> Option<f64> {
    if !rec.has_headers() {
        return None;
    }
    let offset = rec.headers_offset();
    let share = match rec.resource {
        Resource::Document | Resource::Xhr | Resource::Fetch => DOCUMENT_SERVER_RESPONSE_SHARE,
        _ => DEFAULT_SERVER_RESPONSE_SHARE,
    };
    let mut round_trips = 1.0;
    if !reused {
        // DNS, then TCP, then TLS when the scheme is secure.
        round_trips += 1.0;
        if !rec.http3() {
            round_trips += 1.0;
        }
        if rec.tls() {
            round_trips += 1.0;
        }
    }
    Some(((offset - offset * share) / round_trips).max(MIN_HEADERS_RTT_MS))
}

/// Minimum RTT per origin, and the minimum over all estimates (the source's summary entry).
fn rtt_by_origin(records: &[&Record], reused: &[bool]) -> (BTreeMap<String, f64>, Option<f64>) {
    let mut per_origin = BTreeMap::new();
    let mut all = Vec::new();
    for indices in group_by_origin(records).values() {
        let mut estimates = Vec::new();
        for &i in indices {
            rtt_estimates(records[i], reused[i], &mut estimates);
        }
        if let Some(summary) = summarize(estimates.clone()) {
            per_origin.insert(records[indices[0]].origin.clone(), summary.min);
            all.extend(estimates);
        }
    }
    (per_origin, summarize(all).map(|s| s.min))
}

/// Server response time per origin: the measured value where webfold has one, otherwise the time
/// to the response headers less the origin's RTT.
fn response_summaries(
    records: &[&Record],
    rtt: &BTreeMap<String, f64>,
    summary_rtt: Option<f64>,
) -> BTreeMap<String, Summary> {
    let mut out = BTreeMap::new();
    for indices in group_by_origin(records).values() {
        let origin = records[indices[0]].origin.clone();
        let origin_rtt = rtt
            .get(&origin)
            .copied()
            .filter(|v| *v != 0.0)
            .or(summary_rtt)
            .unwrap_or(0.0);
        let mut values = Vec::new();
        for &i in indices {
            let rec = records[i];
            if let Some(measured) = rec.server_response {
                values.push(measured);
            } else if rec.has_headers() {
                values.push((rec.headers_offset() - origin_rtt).max(0.0));
            }
        }
        if let Some(summary) = summarize(values) {
            out.insert(origin, summary);
        }
    }
    out
}

/// Bytes per second over the time at least one response was in flight, from the response headers
/// to the end of each transfer. None when no request qualifies.
fn throughput_bps(records: &[&Record]) -> Option<f64> {
    let mut total_bytes = 0.0;
    let mut boundaries: Vec<(f64, bool)> = Vec::new();
    for rec in records {
        if rec.data
            || rec.from_cache
            || rec.failed
            || rec.status > 300
            || rec.transfer_size == 0.0
            || rec.transfer_size.is_nan()
        {
            continue;
        }
        total_bytes += rec.transfer_size;
        boundaries.push((rec.headers_end / 1000.0, true));
        boundaries.push((rec.end / 1000.0, false));
    }
    if boundaries.is_empty() {
        return None;
    }
    boundaries.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut inflight = 0usize;
    let mut current_start = 0.0;
    let mut total_seconds = 0.0;
    for (time, is_start) in boundaries {
        if is_start {
            if inflight == 0 {
                current_start = time;
            }
            inflight += 1;
        } else {
            inflight = inflight.saturating_sub(1);
            if inflight == 0 {
                total_seconds += time - current_start;
            }
        }
    }
    if total_seconds == 0.0 {
        return None;
    }
    Some(total_bytes * 8.0 / total_seconds)
}

/// What the analyser estimated from the observed requests.
#[derive(Debug, Clone, Default)]
pub(super) struct Analysis {
    pub throughput_bps: f64,
    /// Minimum RTT over the origins; None when no origin had an estimate.
    pub rtt_ms: Option<f64>,
    /// Extra RTT of each origin over the fastest one.
    pub additional_rtt: BTreeMap<String, f64>,
    /// Median server response time per origin, where one could be estimated.
    pub server_response: BTreeMap<String, f64>,
}

/// Estimate the network figures. None when no throughput can be estimated (nothing was
/// transferred over the network).
pub(super) fn analyze(records: &[Record]) -> Option<Analysis> {
    let recs: Vec<&Record> = records.iter().filter(|r| !r.data).collect();
    let throughput_bps = throughput_bps(&recs)?;
    let reused: Vec<bool> = recs.iter().map(|r| r.connection_reused).collect();

    let (rtt_map, summary_rtt) = rtt_by_origin(&recs, &reused);
    let minimum = rtt_map
        .values()
        .copied()
        .chain(summary_rtt)
        .fold(None, |acc: Option<f64>, v| {
            Some(acc.map_or(v, |a| a.min(v)))
        });
    // Lighthouse's summary of no estimates is Math.min() over nothing: infinity. It is a value, not
    // a missing analysis, so the audits show their empty tables.
    let rtt_ms = Some(minimum.unwrap_or(f64::INFINITY));
    let minimum = minimum.unwrap_or(0.0);

    let responses = response_summaries(&recs, &rtt_map, summary_rtt);
    let mut additional_rtt = BTreeMap::new();
    let mut server_response = BTreeMap::new();
    for (origin, summary) in &responses {
        let origin_rtt = rtt_map
            .get(origin)
            .copied()
            .filter(|v| *v != 0.0)
            .unwrap_or(minimum);
        additional_rtt.insert(origin.clone(), origin_rtt - minimum);
        server_response.insert(origin.clone(), summary.median);
    }
    for (origin, rtt) in &rtt_map {
        additional_rtt
            .entry(origin.clone())
            .or_insert(rtt - minimum);
    }

    Some(Analysis {
        throughput_bps,
        rtt_ms,
        additional_rtt,
        server_response,
    })
}
