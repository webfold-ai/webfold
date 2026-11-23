//! Lantern: the simulator behind Lighthouse's throttled metrics. This file owns `Metrics`.

/// Simulated and observed metrics for one page. `None` means the metric could not be computed.
#[derive(Debug, Clone, Default)]
pub struct Metrics {
    /// Why the simulation failed or was skipped, when it was.
    pub error: Option<String>,
}
