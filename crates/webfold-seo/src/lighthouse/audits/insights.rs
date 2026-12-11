//! Lighthouse audits, group `insights`: every performance audit whose id ends in `-insight`. See
//! `audits/mod.rs`.
//!
//! Each insight is the judgement of the matching trace_engine model (`models/trace/insights/*.js`)
//! on webfold's artifacts, with the model's pass and fail conditions and thresholds. `common.rs`
//! holds the shared adapter (Lighthouse's `adaptInsightToAuditProduct`); the insights are grouped by
//! what they read:
//!
//! - `network.rs`: cache, document latency, modern HTTP, render blocking, network dependency tree.
//! - `loading.rs`: LCP breakdown and LCP discovery.
//! - `resources.rs`: image delivery, font display, DOM size, viewport.
//! - `scripts.rs`: legacy JavaScript, duplicated JavaScript, third parties, forced reflow.
//! - `interaction.rs`: INP breakdown and CLS culprits.
//!
//! The savings are Lantern's (`lantern::savings`) for the insights whose model simulates them. The
//! rest of each insight's figures are measured on this host, unthrottled.

mod common;
mod interaction;
mod legacy_patterns;
mod loading;
mod network;
mod resources;
mod scripts;
#[cfg(test)]
mod tests;

use crate::lighthouse::AuditDef;

/// The audits of this group, one per insight id in `config::categories()`.
#[rustfmt::skip]
pub const AUDITS: &[AuditDef] = &[
    AuditDef { id: "cache-insight", run: network::cache_insight },
    AuditDef { id: "cls-culprits-insight", run: interaction::cls_culprits_insight },
    AuditDef { id: "document-latency-insight", run: network::document_latency_insight },
    AuditDef { id: "dom-size-insight", run: resources::dom_size_insight },
    AuditDef { id: "duplicated-javascript-insight", run: scripts::duplicated_javascript_insight },
    AuditDef { id: "font-display-insight", run: resources::font_display_insight },
    AuditDef { id: "forced-reflow-insight", run: scripts::forced_reflow_insight },
    AuditDef { id: "image-delivery-insight", run: resources::image_delivery_insight },
    AuditDef { id: "inp-breakdown-insight", run: interaction::inp_breakdown_insight },
    AuditDef { id: "lcp-breakdown-insight", run: loading::lcp_breakdown_insight },
    AuditDef { id: "lcp-discovery-insight", run: loading::lcp_discovery_insight },
    AuditDef { id: "legacy-javascript-insight", run: scripts::legacy_javascript_insight },
    AuditDef { id: "modern-http-insight", run: network::modern_http_insight },
    AuditDef { id: "network-dependency-tree-insight", run: network::network_dependency_tree_insight },
    AuditDef { id: "render-blocking-insight", run: network::render_blocking_insight },
    AuditDef { id: "third-parties-insight", run: scripts::third_parties_insight },
    AuditDef { id: "viewport-insight", run: resources::viewport_insight },
];
