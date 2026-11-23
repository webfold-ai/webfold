//! `script-treemap-data`: the sizes of each script, for a treemap view. Informative.
//!
//! Lighthouse splits each bundle into its modules with its source maps. Webfold's artifacts keep
//! no per-source byte counts, so each script is one node here, and the bundle split is named in a
//! warning rather than guessed.

use serde_json::{json, Value};

use crate::lighthouse::artifacts::ScriptArtifact;
use crate::lighthouse::audits::best_practices::common::{base, error, scored};
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

use crate::lighthouse::audits::best_practices::common::fact_gap;
use super::shared::{request_index, truncate};

/// One script as a treemap node: its name, its decoded and encoded sizes, and the unused bytes
/// when the engine reported coverage.
fn node_for(script: &ScriptArtifact, transfer: Option<u64>) -> Value {
    let resource = if script.resource_size > 0 {
        script.resource_size
    } else {
        script.length
    };
    let name = if script.inline {
        let text = script.content.as_deref().unwrap_or("").trim_start();
        format!("(inline) {}", truncate(text, 15, "…"))
    } else {
        script.url.clone()
    };
    let encoded = transfer.unwrap_or(resource);
    let mut node = json!({
        "name": name,
        "resourceBytes": resource,
        "encodedBytes": encoded,
    });
    if let Some(executed) = script.executed_bytes {
        node["unusedBytes"] = Value::from(resource.saturating_sub(executed));
    }
    node
}

/// `script-treemap-data`: one node per script, sized from the artifacts.
pub(super) fn script_treemap_data(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "script-treemap-data",
        ScoreDisplayMode::Informative,
        "Script size data",
        "Script sizes for the treemap view.",
    );
    let scripts = &cx.artifacts.scripts;
    if let Some(reason) = fact_gap(cx.artifacts, &[]) {
        return error(out, reason);
    }
    let requests = &cx.artifacts.network_requests;
    let mut split = 0usize;
    let nodes: Vec<Value> = scripts
        .iter()
        .map(|script| {
            let transfer = if script.inline {
                None
            } else {
                request_index(requests, &script.url)
                    .map(|i| requests[i].transfer_size)
                    .or(Some(script.transfer_size).filter(|&bytes| bytes > 0))
            };
            let mut node = node_for(script, transfer);
            let sizes = cx
                .artifacts
                .source_maps
                .iter()
                .find(|m| m.script_url == script.url && m.valid && !m.source_sizes.is_empty())
                .map(|m| &m.source_sizes);
            if let Some(sizes) = sizes {
                split += 1;
                let children: Vec<Value> = sizes
                    .iter()
                    .map(|(name, bytes)| json!({"name": name, "resourceBytes": bytes}))
                    .collect();
                node["children"] = Value::Array(children);
            }
            node
        })
        .collect();
    if split < scripts.len() {
        out.warnings.push(
            "Scripts without a usable source map are one node each; the modules inside them are not split."
                .to_string(),
        );
    }
    out.details = Some(json!({"type": "treemap-data", "nodes": nodes}));
    scored(out, 1.0)
}
