//! Lighthouse audits, group `agentic`. See `audits/mod.rs`.
//!
//! The WebMCP audits are in `agentic/webmcp.rs`, the discovery audits (`llms-txt`, `ard-schema`)
//! in `agentic/discovery.rs`, and the accessibility-tree audit in `agentic/accessibility_tree.rs`.
//! `cumulative-layout-shift` is listed in this category too, but it is one audit, registered by
//! the performance group.

use crate::lighthouse::AuditDef;

mod accessibility_tree;
mod ard_manifest;
mod discovery;
#[cfg(test)]
mod tests;
mod webmcp;

/// The audits of this group, one per agentic audit id in `config::categories()` that no other
/// group registers.
#[rustfmt::skip]
pub const AUDITS: &[AuditDef] = &[
    AuditDef { id: "agent-accessibility-tree", run: accessibility_tree::agent_accessibility_tree },
    AuditDef { id: "webmcp-registered-tools", run: webmcp::webmcp_registered_tools },
    AuditDef { id: "webmcp-form-coverage", run: webmcp::webmcp_form_coverage },
    AuditDef { id: "webmcp-schema-validity", run: webmcp::webmcp_schema_validity },
    AuditDef { id: "llms-txt", run: discovery::llms_txt },
    AuditDef { id: "ard-schema", run: discovery::ard_schema },
];
