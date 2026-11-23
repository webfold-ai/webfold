//! Offline tests for the Lantern port, on hand-built artifacts. The hand calculations are in the
//! test comments. The Lantern package ships no test cases with expected values (its `tests`
//! directories hold only tsconfig files), so every expected number here comes from the arithmetic
//! of the model, not from a fixture.

use super::metrics::observed_speed_index;
use crate::lighthouse::artifacts::{
    Artifacts, MainThreadTask, NetworkRequest, ObservedTimings, Priority, ResourceType, UrlArtifact,
};
use crate::lighthouse::lantern::{self, Metrics, WhatIf};
use crate::lighthouse::{FormFactor, Settings};

const DOC: &str = "https://example.com/";
const CSS: &str = "https://example.com/site.css";
const JS: &str = "https://example.com/app.js";

fn settings(form_factor: FormFactor) -> Settings {
    Settings {
        form_factor,
        only_categories: Vec::new(),
        live_network: false,
    }
}

fn mobile() -> Settings {
    settings(FormFactor::Mobile)
}

fn request(
    url: &str,
    resource_type: ResourceType,
    start: f64,
    headers: f64,
    end: f64,
    transfer: u64,
) -> NetworkRequest {
    NetworkRequest {
        id: 0,
        url: url.to_string(),
        resource_type,
        status: 200,
        failed: false,
        mime_type: None,
        protocol: Some("http/1.1".to_string()),
        priority: Priority::Medium,
        is_secure: url.starts_with("https"),
        transfer_size: transfer,
        resource_size: transfer * 3,
        start_ms: start,
        response_headers_ms: headers,
        end_ms: end,
        server_response_ms: Some(40.0),
        connection_reused: false,
        from_cache: false,
        initiator: None,
        initiator_type: "other",
        redirect_destination: None,
        render_blocking: false,
        response_headers: Vec::new(),
        first_party: true,
        entity: None,
    }
}

/// The main document: starts at 0, headers at `headers`, ends at `end`, very high priority.
fn document(headers: f64, end: f64, transfer: u64) -> NetworkRequest {
    let mut doc = request(DOC, ResourceType::Document, 0.0, headers, end, transfer);
    doc.priority = Priority::VeryHigh;
    doc
}

/// Number the requests as `Artifacts::network_requests` numbers them.
fn numbered(mut requests: Vec<NetworkRequest>) -> Vec<NetworkRequest> {
    for (i, r) in requests.iter_mut().enumerate() {
        r.id = i;
    }
    requests
}

fn page(requests: Vec<NetworkRequest>, observed: ObservedTimings) -> Artifacts {
    Artifacts {
        network_requests: numbered(requests),
        url: UrlArtifact {
            requested_url: DOC.to_string(),
            main_document_url: DOC.to_string(),
            final_displayed_url: DOC.to_string(),
        },
        observed,
        ..Artifacts::default()
    }
}

fn observed_fcp(fcp: f64) -> ObservedTimings {
    ObservedTimings {
        fcp_ms: Some(fcp),
        ..ObservedTimings::default()
    }
}

fn value_of(metric: &Option<crate::lighthouse::lantern::MetricValue>) -> f64 {
    metric.as_ref().map_or(f64::NAN, |m| m.value)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

/// A single document with a 5 KB body, a 40 ms server response, and a cold HTTPS connection.
fn single_document() -> Artifacts {
    page(vec![document(700.0, 790.0, 5_000)], observed_fcp(800.0))
}

/// Hand calculation for `single_document` on mobile (150 ms RTT, 4x CPU):
///   DNS lookup                 2 RTT          = 300 ms
///   TCP handshake              1.5 RTT        = 225 ms (three one-way trips)
///   TLS handshake              1 RTT          = 150 ms
///   Server response            measured       =  40 ms
///   First byte back            0.5 RTT        =  75 ms
///   Total to first byte                       = 790 ms
/// The 5 KB body fits in the initial window of 10 segments (14600 bytes), so no further round
/// trips are needed and the document ends at its first byte.
#[test]
fn single_document_fcp_matches_hand_calculation() {
    let metrics = lantern::simulate(&single_document(), &mobile());
    assert!(metrics.error.is_none(), "{:?}", metrics.error);
    let fcp = metrics.first_contentful_paint.expect("FCP is simulated");
    assert!(fcp.simulated);
    assert!(close(fcp.value, 790.0), "FCP was {}", fcp.value);
    assert!(close(fcp.optimistic.unwrap_or(0.0), 790.0));
    assert!(close(fcp.pessimistic.unwrap_or(0.0), 790.0));

    // TTFB: two round trips, one more for TCP and one more for TLS, plus the 40 ms server
    // response: 4 * 150 + 40 = 640 ms.
    let ttfb = metrics.time_to_first_byte.expect("TTFB is simulated");
    assert!(
        close(ttfb.value, 150.0 * 4.0 + 40.0),
        "TTFB was {}",
        ttfb.value
    );

    // The analyser: headers at 700 ms, four connection round trips (DNS, TCP, TLS, request),
    // 90% of the headers time is server response, so (700 - 630) / 4 = 17.5 ms, scaled by 0.3.
    assert!(
        close(metrics.rtt_ms.unwrap_or(0.0), 5.25),
        "rtt {:?}",
        metrics.rtt_ms
    );
    let kbps = metrics.throughput_kbps.unwrap_or(0.0);
    // 5000 bytes over 90 ms: 444444 bits per second, which is 434.03 Kbps.
    assert!((kbps - 434.03).abs() < 0.01, "throughput {kbps}");
    assert_eq!(
        metrics.additional_rtt_by_origin,
        vec![("https://example.com".to_string(), 0.0)]
    );
    assert_eq!(
        metrics.server_response_time_by_origin,
        vec![("https://example.com".to_string(), 40.0)]
    );
    assert_eq!(metrics.request_end_ms, vec![790.0]);
    assert!(metrics.simulated_tasks.is_empty());

    // Observed-only metrics are copied, never simulated.
    let cls = metrics.cumulative_layout_shift.clone();
    assert!(cls.is_none());
    let mut observed = single_document();
    observed.observed.cls = Some(0.07);
    observed.observed.inp_ms = Some(180.0);
    let copied = lantern::simulate(&observed, &mobile());
    let cls = copied.cumulative_layout_shift.expect("CLS is observed");
    assert!(!cls.simulated && cls.optimistic.is_none() && close(cls.value, 0.07));
    let inp = copied.interaction_to_next_paint.expect("INP is observed");
    assert!(!inp.simulated && close(inp.value, 180.0));
}

/// The document, then a render-blocking stylesheet and script that both start when it ends.
/// The stylesheet reuses the document's warm connection (190 ms: one RTT to the first byte plus
/// the server response, and the one-way trip back), and the script takes a fresh connection
/// (DNS is cached, so 375 ms for TCP and TLS, then 115 ms more: 490 ms). Blocking both gives
/// FCP = 790 + 490 = 1280 ms. Making both non-blocking leaves the document alone: 790 ms.
fn page_with_css_and_script(blocking: bool) -> Artifacts {
    let mut css = request(CSS, ResourceType::Stylesheet, 790.0, 980.0, 980.0, 5_000);
    css.initiator = Some(0);
    css.initiator_type = "parser";
    css.priority = if blocking {
        Priority::VeryHigh
    } else {
        Priority::Low
    };
    css.render_blocking = blocking;
    let mut js = request(JS, ResourceType::Script, 790.0, 1000.0, 1280.0, 5_000);
    js.initiator = Some(0);
    js.initiator_type = "parser";
    js.priority = if blocking {
        Priority::High
    } else {
        Priority::Low
    };
    js.render_blocking = blocking;
    page(
        vec![document(700.0, 790.0, 5_000), css, js],
        observed_fcp(1500.0),
    )
}

#[test]
fn render_blocking_resources_delay_fcp_and_deferring_them_drops_it() {
    let blocking = lantern::simulate(&page_with_css_and_script(true), &mobile());
    let deferred = lantern::simulate(&page_with_css_and_script(false), &mobile());
    assert!(blocking.error.is_none(), "{:?}", blocking.error);
    let with = value_of(&blocking.first_contentful_paint);
    let without = value_of(&deferred.first_contentful_paint);
    assert!(close(with, 1280.0), "blocking FCP was {with}");
    assert!(close(without, 790.0), "deferred FCP was {without}");
    assert!(without < with);
}

/// One 500 ms task after the document, with no URL attribution. Under 4x slowdown it takes 2000
/// ms of simulated time, from 790 to 2790.
///   FCP                                   790 ms (the document alone)
///   TTI                                   2790 ms (the long task ends last)
///   TBT: blocking part beyond 50 ms       2000 - 50 = 1950 ms
///   Max Potential FID                     2000 ms (the longest task after FCP)
#[test]
fn long_task_under_4x_slowdown_sets_tbt_and_max_potential_fid() {
    let mut artifacts = single_document();
    artifacts.main_thread_tasks = vec![MainThreadTask {
        start_ms: 800.0,
        duration_ms: 500.0,
        group: "other",
        url: None,
        forced_reflow: false,
        ..Default::default()
    }];
    artifacts.observed.lcp_ms = Some(900.0);
    let metrics = lantern::simulate(&artifacts, &mobile());
    assert!(metrics.error.is_none(), "{:?}", metrics.error);
    assert!(close(value_of(&metrics.first_contentful_paint), 790.0));
    assert!(
        close(value_of(&metrics.interactive), 2790.0),
        "TTI {:?}",
        metrics.interactive
    );
    assert!(
        close(value_of(&metrics.total_blocking_time), 1950.0),
        "TBT {:?}",
        metrics.total_blocking_time
    );
    assert!(
        close(value_of(&metrics.max_potential_fid), 2000.0),
        "FID {:?}",
        metrics.max_potential_fid
    );
    assert_eq!(metrics.simulated_tasks, vec![(790.0, 2000.0)]);
    assert_eq!(
        metrics.simulated_task_source.len(),
        metrics.simulated_tasks.len()
    );
}

/// The same document on desktop: 40 ms RTT and no CPU slowdown. Its first byte takes 5 RTT plus the
/// server response: 5 * 40 + 40 = 240 ms. Mobile is 790 ms.
#[test]
fn desktop_is_faster_than_mobile() {
    let mobile_fcp =
        value_of(&lantern::simulate(&single_document(), &mobile()).first_contentful_paint);
    let desktop = lantern::simulate(&single_document(), &settings(FormFactor::Desktop));
    let desktop_fcp = value_of(&desktop.first_contentful_paint);
    assert!(close(desktop_fcp, 240.0), "desktop FCP was {desktop_fcp}");
    assert!(close(mobile_fcp, 790.0));
    assert!(desktop_fcp < mobile_fcp);
    assert!(close(desktop.rtt_ms.unwrap_or(0.0), 5.25));
}

/// The document and twelve small scripts it starts, on one origin.
fn many_small_resources(protocol: &str) -> Artifacts {
    let mut requests = vec![document(700.0, 790.0, 5_000)];
    for k in 0..12 {
        let mut script = request(
            &format!("https://example.com/part-{k}.js"),
            ResourceType::Script,
            790.0,
            800.0,
            810.0,
            2_000,
        );
        script.initiator = Some(0);
        script.initiator_type = "parser";
        requests.push(script);
    }
    for r in &mut requests {
        r.protocol = Some(protocol.to_string());
    }
    page(requests, observed_fcp(1000.0))
}

/// HTTP/1.1 opens six connections to the origin, and the twelve scripts are spread over them:
/// two waves of warm and cold connections, about 680 ms after the document. HTTP/2 uses one
/// connection, and a warm one serves a whole window at once: the first script's window carries the
/// bytes of the rest, so all twelve finish one round trip after the document. The model gives
/// HTTP/2 the lower completion time, and this test pins that direction and the 150 ms
/// round-trip cost of the first request.
#[test]
fn http2_finishes_many_small_resources_before_http1() {
    let last_end = |artifacts: &Artifacts| {
        lantern::simulate(artifacts, &mobile())
            .request_end_ms
            .iter()
            .copied()
            .fold(0.0_f64, f64::max)
    };
    let h1 = last_end(&many_small_resources("http/1.1"));
    let h2 = last_end(&many_small_resources("h2"));
    assert!(h2 < h1, "h2 {h2} should finish before http/1.1 {h1}");
    assert!(close(h2, 940.0), "h2 finished at {h2}");
}

/// The document and a 60 KB render-blocking stylesheet on a warm connection. The stylesheet takes
/// 190 ms to its first byte, then 300 ms to download: its first window is 14600 bytes, the second
/// adds 29200 and the third 30660, so two round trips follow the first window. Halving it to 30 KB
/// needs one round trip after the first window, so 150 ms less. The optimistic FCP drops by 150 ms.
#[test]
fn savings_for_a_halved_stylesheet_are_150_ms() {
    let mut css = request(CSS, ResourceType::Stylesheet, 790.0, 980.0, 1280.0, 60_000);
    css.initiator = Some(0);
    css.initiator_type = "parser";
    css.priority = Priority::VeryHigh;
    css.render_blocking = true;
    let artifacts = page(
        vec![document(700.0, 790.0, 5_000), css],
        observed_fcp(2000.0),
    );
    let change = WhatIf {
        wasted_bytes: vec![(1, 30_000)],
        ..WhatIf::default()
    };
    let saved = lantern::savings(&artifacts, &mobile(), &change);
    assert!(close(saved.fcp_ms, 150.0), "FCP savings {}", saved.fcp_ms);
    // No LCP was observed, so there is no LCP graph and no LCP saving.
    assert!(close(saved.lcp_ms, 0.0));
    let none = lantern::savings(&artifacts, &mobile(), &WhatIf::default());
    assert!(close(none.fcp_ms, 0.0));
}

#[test]
fn simulation_is_deterministic() {
    let artifacts = page_with_css_and_script(true);
    let first = format!("{:?}", lantern::simulate(&artifacts, &mobile()));
    let second = format!("{:?}", lantern::simulate(&artifacts, &mobile()));
    assert_eq!(first, second);
    let s1 = format!(
        "{:?}",
        lantern::savings(&artifacts, &mobile(), &WhatIf::default())
    );
    let s2 = format!(
        "{:?}",
        lantern::savings(&artifacts, &mobile(), &WhatIf::default())
    );
    assert_eq!(s1, s2);
}

fn assert_no_numbers(metrics: &Metrics) {
    assert!(metrics.first_contentful_paint.is_none());
    assert!(metrics.largest_contentful_paint.is_none());
    assert!(metrics.speed_index.is_none());
    assert!(metrics.interactive.is_none());
    assert!(metrics.total_blocking_time.is_none());
    assert!(metrics.max_potential_fid.is_none());
    assert!(metrics.time_to_first_byte.is_none());
    assert!(metrics.request_end_ms.is_empty());
    assert!(metrics.rtt_ms.is_none());
}

#[test]
fn errored_artifacts_give_an_error_and_no_numbers() {
    let mut artifacts = single_document();
    artifacts.error = Some("the browser crashed".to_string());
    let metrics = lantern::simulate(&artifacts, &mobile());
    assert!(metrics
        .error
        .as_deref()
        .is_some_and(|e| e.contains("browser crashed")));
    assert_no_numbers(&metrics);
    let saved = lantern::savings(&artifacts, &mobile(), &WhatIf::default());
    assert!(close(saved.fcp_ms, 0.0) && close(saved.lcp_ms, 0.0));
}

#[test]
fn no_requests_gives_an_error_and_no_numbers() {
    let metrics = lantern::simulate(&page(Vec::new(), observed_fcp(800.0)), &mobile());
    assert!(metrics
        .error
        .as_deref()
        .is_some_and(|e| e.contains("no network requests")));
    assert_no_numbers(&metrics);
}

#[test]
fn missing_fcp_leaves_fcp_and_its_dependents_empty_with_a_reason() {
    let mut artifacts = single_document();
    artifacts.observed.fcp_ms = None;
    artifacts.observed.lcp_ms = Some(900.0);
    let metrics = lantern::simulate(&artifacts, &mobile());
    let error = metrics.error.clone().unwrap_or_default();
    assert!(
        error.contains("First Contentful Paint"),
        "error was {error}"
    );
    assert!(metrics.first_contentful_paint.is_none());
    assert!(metrics.largest_contentful_paint.is_none());
    assert!(metrics.speed_index.is_none());
    // The request timings do not depend on the observed FCP, so they are still reported.
    assert_eq!(metrics.request_end_ms, vec![790.0]);
    // TTFB depends only on the network analysis and is still computed.
    assert!(metrics.time_to_first_byte.is_some());
}

#[test]
fn missing_main_document_is_an_error() {
    let mut artifacts = single_document();
    artifacts.url.main_document_url = "https://example.com/other".to_string();
    let metrics = lantern::simulate(&artifacts, &mobile());
    assert!(metrics
        .error
        .as_deref()
        .is_some_and(|e| e.contains("main document")));
    // The network analysis uses the requests alone, so its estimates still stand.
    assert!(metrics.rtt_ms.is_some());
    assert!(metrics.first_contentful_paint.is_none());
    assert!(metrics.request_end_ms.is_empty());
}

#[test]
fn observed_speed_index_is_the_area_above_the_progress_curve() {
    // Progress is 0.5 at 500 ms and 1.0 at 1000 ms. The area above the curve is
    // 500 * (1 - 0.25) + 500 * (1 - 0.75) = 375 + 125 = 500.
    let si = observed_speed_index(&[(500.0, 0.5), (1000.0, 1.0)]);
    assert!(si.is_some_and(|v| close(v, 500.0)), "{si:?}");
}
