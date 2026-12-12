//! The MCP-shaped SEO surface: the `site_audit` tool body and the SEO analysis JSON shape.
//!
//! These lived in webfold's `mcp` module (`src/mcp/site_audit.rs`, `src/mcp/seo_output.rs`).
//! They moved with the SEO modules they judge; webfold's MCP server no longer links them.

pub use webfold::mcp::JsonValue;

use crate::seo;
use crate::seo_probe::AuditOptions;
use crate::seo_report::ReportOptions;
use webfold::fetch::FetchBackend;
use webfold::mcp::json_value_to_string;

pub mod seo_output;
pub mod site_audit;

pub use seo_output::seo_to_json;

/// The `site_audit` report for the command line: runs the audit on the calling thread (not
/// inside an async task) and returns the JSON object the MCP tool returns.
pub fn site_audit_report(
    backend: &dyn FetchBackend,
    rt: &tokio::runtime::Handle,
    url: &str,
    max_pages: usize,
    options: &AuditOptions,
) -> Result<String, String> {
    site_audit_report_with(
        backend,
        rt,
        url,
        max_pages,
        options,
        &ReportOptions::default(),
    )
}

/// `site_audit_report` with the report options (policy, extractor selectors, search strings) given explicitly.
pub fn site_audit_report_with(
    backend: &dyn FetchBackend,
    rt: &tokio::runtime::Handle,
    url: &str,
    max_pages: usize,
    options: &AuditOptions,
    reporting: &ReportOptions,
) -> Result<String, String> {
    let value = site_audit::run_with(backend, rt, url, max_pages, options, reporting)?;
    Ok(json_value_to_string(&value))
}

// Kept in scope for `seo_output`'s `use super::*`.
#[allow(unused_imports)]
use seo::SeoAnalysis;
