//! Lighthouse audits, group `diagnostics`: the performance audits that are neither a metric nor an
//! insight. See `audits/mod.rs`.
//!
//! - `shared.rs`: fact gaps, transfer-size estimates, the savings result, the detail shapes.
//! - `minify.rs`: the minification estimator for CSS and JavaScript.
//! - `bytes.rs`: `unminified-css`, `unminified-javascript`, `unused-css-rules`, `unused-javascript`,
//!   `total-byte-weight`.
//! - `timing.rs`: `bootup-time`, `mainthread-work-breakdown`, `long-tasks`, `main-thread-tasks`.
//! - `network.rs`: `network-requests`, `network-rtt`, `network-server-latency`, `resource-summary`,
//!   `diagnostics`.
//! - `page.rs`: `server-response-time`, `redirects`, `bf-cache`, `user-timings`.
//! - `visual.rs`: `layout-shifts`, `non-composited-animations`, `unsized-images`,
//!   `final-screenshot`, `screenshot-thumbnails`.
//! - `scripts.rs`: `script-treemap-data`.

use crate::lighthouse::AuditDef;

mod bytes;
mod minify;
mod network;
mod page;
mod scripts;
mod shared;
mod timing;
mod visual;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_bytes;
#[cfg(test)]
mod tests_rest;

/// The audits of this group: one per performance audit id that is neither a metric nor an insight.
#[rustfmt::skip]
pub const AUDITS: &[AuditDef] = &[
    AuditDef { id: "bf-cache", run: page::bf_cache },
    AuditDef { id: "bootup-time", run: timing::bootup_time },
    AuditDef { id: "diagnostics", run: network::diagnostics_summary },
    AuditDef { id: "final-screenshot", run: visual::final_screenshot },
    AuditDef { id: "layout-shifts", run: visual::layout_shifts },
    AuditDef { id: "long-tasks", run: timing::long_tasks },
    AuditDef { id: "main-thread-tasks", run: timing::main_thread_tasks },
    AuditDef { id: "mainthread-work-breakdown", run: timing::mainthread_work_breakdown },
    AuditDef { id: "network-requests", run: network::network_requests },
    AuditDef { id: "network-rtt", run: network::network_rtt },
    AuditDef { id: "network-server-latency", run: network::network_server_latency },
    AuditDef { id: "non-composited-animations", run: visual::non_composited_animations },
    AuditDef { id: "redirects", run: page::redirects },
    AuditDef { id: "resource-summary", run: network::resource_summary },
    AuditDef { id: "screenshot-thumbnails", run: visual::screenshot_thumbnails },
    AuditDef { id: "script-treemap-data", run: scripts::script_treemap_data },
    AuditDef { id: "server-response-time", run: page::server_response_time },
    AuditDef { id: "total-byte-weight", run: bytes::total_byte_weight },
    AuditDef { id: "unminified-css", run: bytes::unminified_css },
    AuditDef { id: "unminified-javascript", run: bytes::unminified_javascript },
    AuditDef { id: "unsized-images", run: visual::unsized_images },
    AuditDef { id: "unused-css-rules", run: bytes::unused_css_rules },
    AuditDef { id: "unused-javascript", run: bytes::unused_javascript },
    AuditDef { id: "user-timings", run: page::user_timings },
];
