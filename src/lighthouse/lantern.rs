//! Lantern: the simulator behind Lighthouse's throttled metrics. This file owns `Metrics`,
//! `Simulation` and `simulate`.
//!
//! A port of the Lantern code Lighthouse 13.6.0 uses (`@paulirish/trace_engine` 0.0.69,
//! `models/trace/lantern/`): the page dependency graph of network and CPU nodes, the network
//! analyser, the connection-pool simulator, and the metric classes that run an optimistic and a
//! pessimistic graph and blend them. The inputs are webfold's own observations
//! (`Artifacts::network_requests` and `Artifacts::main_thread_tasks`), not a Chrome trace.

use super::artifacts::Artifacts;
use super::Settings;

/// Network and CPU conditions to simulate. Lighthouse's defaults: mobile 150 ms RTT,
/// 1638.4 Kbps, 4x CPU; desktop 40 ms RTT, 10240 Kbps, 1x CPU.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Throttling {
    pub rtt_ms: f64,
    pub throughput_kbps: f64,
    pub cpu_slowdown_multiplier: f64,
}

/// One simulated or observed metric.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MetricValue {
    /// The value Lighthouse would report: milliseconds, or unitless for CLS.
    pub value: f64,
    /// The optimistic and pessimistic estimates the value was blended from, for simulated metrics.
    pub optimistic: Option<f64>,
    pub pessimistic: Option<f64>,
    /// True for a Lantern estimate, false for an observation.
    pub simulated: bool,
}

/// Simulated and observed metrics for one page. `None` means the metric could not be computed.
#[derive(Debug, Clone, Default)]
pub struct Metrics {
    /// Why the simulation failed or was skipped, when it was.
    pub error: Option<String>,
    pub first_contentful_paint: Option<MetricValue>,
    pub largest_contentful_paint: Option<MetricValue>,
    pub speed_index: Option<MetricValue>,
    pub total_blocking_time: Option<MetricValue>,
    pub interactive: Option<MetricValue>,
    pub max_potential_fid: Option<MetricValue>,
    /// Never simulated: taken from webfold's layout-shift model.
    pub cumulative_layout_shift: Option<MetricValue>,
    /// Never simulated: from the interactions webfold dispatched, when any.
    pub interaction_to_next_paint: Option<MetricValue>,
    pub time_to_first_byte: Option<MetricValue>,
    /// Estimates behind the simulation, as Lighthouse's network analysis reports them.
    pub rtt_ms: Option<f64>,
    pub throughput_kbps: Option<f64>,
    /// Per origin: extra round-trip time over the fastest origin, and server response time.
    pub additional_rtt_by_origin: Vec<(String, f64)>,
    pub server_response_time_by_origin: Vec<(String, f64)>,
    /// Simulated end time of every request (index as in `Artifacts::network_requests`), from the
    /// pessimistic full-load graph. Empty when the simulation did not run.
    pub request_end_ms: Vec<f64>,
    /// Simulated main-thread tasks (start, duration) with the CPU slowdown applied.
    pub simulated_tasks: Vec<(f64, f64)>,
}

/// A change to try: how the simulated load differs when some requests shrink or disappear. This is
/// how Lighthouse estimates the savings of an opportunity.
#[derive(Debug, Clone, Default)]
pub struct WhatIf {
    /// Request index and the bytes to take off its transfer size.
    pub wasted_bytes: Vec<(usize, u64)>,
    /// Request indexes to treat as no longer render blocking (deferred).
    pub deferred: Vec<usize>,
    /// Request indexes to remove from the load.
    pub removed: Vec<usize>,
}

/// Milliseconds saved per metric by a [`WhatIf`], never negative, rounded to 10 ms as Lighthouse
/// does.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Savings {
    pub fcp_ms: f64,
    pub lcp_ms: f64,
}

/// The throttling Lighthouse applies for the run's form factor.
pub fn throttling_for(settings: &Settings) -> Throttling {
    match settings.form_factor {
        super::FormFactor::Mobile => Throttling {
            rtt_ms: 150.0,
            throughput_kbps: 1638.4,
            cpu_slowdown_multiplier: 4.0,
        },
        super::FormFactor::Desktop => Throttling {
            rtt_ms: 40.0,
            throughput_kbps: 10240.0,
            cpu_slowdown_multiplier: 1.0,
        },
    }
}

/// Simulate the page load and compute every metric.
pub fn simulate(artifacts: &Artifacts, settings: &Settings) -> Metrics {
    let _ = (artifacts, settings);
    Metrics {
        error: Some("the Lantern simulation is not built yet".to_string()),
        ..Metrics::default()
    }
}

/// Estimate what a change to the load would save.
pub fn savings(artifacts: &Artifacts, settings: &Settings, change: &WhatIf) -> Savings {
    let _ = (artifacts, settings, change);
    Savings::default()
}
