//! The three WebMCP audits, after `core/audits/webmcp-registered-tools.js`,
//! `webmcp-form-coverage.js` and `webmcp-schema-validity.js`. All read `Artifacts::web_mcp`.
//!
//! `WebMcp` has no "supported by the engine" flag. The source's not-supported branch is taken
//! here only when the gather failed or `gaps` names WebMCP; otherwise the page's tools and forms
//! are the facts, and an empty `WebMcp` means the page has none.

use crate::lighthouse::artifacts::facts;
use serde_json::{json, Value};

use crate::lighthouse::artifacts::IssueEntry;
use crate::lighthouse::audits::best_practices::common::{
    base, list, list_section, node, not_applicable, require, scored, table,
};
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

/// Tools above this count get a warning (`MAX_RECOMMENDED_TOOLS` in the source).
const MAX_RECOMMENDED_TOOLS: usize = 40;

pub fn webmcp_registered_tools(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "webmcp-registered-tools",
        ScoreDisplayMode::Informative,
        "WebMCP tools are registered",
        "Lists the tools the page offers to AI agents, whether registered from script or declared on forms.",
    );
    if let Some(gap) = require(cx, &out, &[facts::WEBMCP_TOOLS]) {
        return gap;
    }
    let tools = &cx.artifacts.web_mcp.tools;
    let mut imperative = Vec::new();
    let mut declarative = Vec::new();
    for tool in tools {
        let schema = tool
            .input_schema
            .as_ref()
            .map(|v| serde_json::to_string_pretty(v).unwrap_or_default());
        let description = tool.description.clone().unwrap_or_default();
        if tool.source == "form" {
            let element = tool
                .selector
                .as_deref()
                .map_or_else(|| json!("form element"), |s| node(s, ""));
            declarative.push(json!({
                "tool": tool.name,
                "description": description,
                "element": element,
                "inputSchema": schema,
            }));
        } else {
            imperative.push(json!({
                "tool": tool.name,
                "description": description,
                "inputSchema": schema,
            }));
        }
    }
    let mut sections = Vec::new();
    if !imperative.is_empty() {
        sections.push(list_section(
            "Tools registered from script",
            table(
                &[
                    ("tool", "text", "Tool name"),
                    ("description", "text", "Description"),
                    ("inputSchema", "code", "Input schema"),
                ],
                imperative,
            ),
        ));
    }
    if !declarative.is_empty() {
        sections.push(list_section(
            "Tools declared on forms",
            table(
                &[
                    ("tool", "text", "Tool name"),
                    ("description", "text", "Description"),
                    ("element", "node", "Element"),
                    ("inputSchema", "code", "Input schema"),
                ],
                declarative,
            ),
        ));
    }
    if !sections.is_empty() {
        out.details = Some(list(sections));
        if tools.len() > MAX_RECOMMENDED_TOOLS {
            out.warnings.push(format!(
                "{} tools are registered; more than {MAX_RECOMMENDED_TOOLS} costs model context, adds latency and makes tool choice harder",
                tools.len()
            ));
        }
    }
    scored(out, 1.0)
}

pub fn webmcp_form_coverage(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "webmcp-form-coverage",
        ScoreDisplayMode::Informative,
        "Forms declare WebMCP tools",
        "Each form names a tool or describes itself, so an agent can tell what the form does.",
    );
    if let Some(gap) = require(cx, &out, &[facts::WEBMCP_FORMS]) {
        return gap;
    }
    let forms = &cx.artifacts.web_mcp.forms;
    if forms.is_empty() {
        return not_applicable(out);
    }
    let missing: Vec<_> = forms
        .iter()
        .filter(|f| {
            let has_name = f.tool_name.as_deref().is_some_and(|s| !s.is_empty());
            let has_description = f.tool_description.as_deref().is_some_and(|s| !s.is_empty());
            !has_name && !has_description
        })
        .collect();
    if missing.is_empty() {
        // Every form is annotated: a pass, shown as a binary result.
        out.score_display_mode = ScoreDisplayMode::Binary;
        return scored(out, 1.0);
    }
    out.display_value = Some(if missing.len() == 1 {
        "1 form missing annotations".to_string()
    } else {
        format!("{} forms missing annotations", missing.len())
    });
    let items: Vec<Value> = missing
        .iter()
        .map(|f| json!({"node": node(&f.selector, &f.snippet)}))
        .collect();
    out.details = Some(table(&[("node", "node", "Form")], items));
    scored(out, 1.0)
}

pub fn webmcp_schema_validity(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "webmcp-schema-validity",
        ScoreDisplayMode::Binary,
        "WebMCP form schemas are valid",
        "Forms that declare tools give each tool a name, a description and named parameters.",
    );
    if let Some(gap) = require(cx, &out, &[facts::WEBMCP_TOOLS]) {
        return gap;
    }
    let web_mcp = &cx.artifacts.web_mcp;
    if web_mcp.tools.is_empty() && web_mcp.schema_issues.is_empty() {
        return not_applicable(out);
    }
    // Unique by element and kind, keeping the first; errors sort before warnings.
    let mut unique: Vec<&IssueEntry> = Vec::new();
    for issue in &web_mcp.schema_issues {
        let seen = unique
            .iter()
            .any(|u| u.url == issue.url && u.kind == issue.kind);
        if !seen {
            unique.push(issue);
        }
    }
    unique.sort_by_key(|issue| severity_rank(&issue.kind));
    let has_errors = unique
        .iter()
        .any(|issue| severity_of(&issue.kind) == Some(Severity::Error));
    let items: Vec<Value> = unique
        .iter()
        .map(|issue| {
            let mut item = json!({"issue": issue_text(issue)});
            if let Some(url) = &issue.url {
                item["element"] = node(url, "");
            }
            item
        })
        .collect();
    let raw = if has_errors {
        0.0
    } else if items.is_empty() {
        1.0
    } else {
        0.5
    };
    if !items.is_empty() {
        out.details = Some(table(
            &[("element", "node", "Element"), ("issue", "text", "Issue")],
            items,
        ));
    }
    scored(out, raw)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Severity {
    Error,
    Warning,
}

/// The severity of a known schema issue kind; `None` for a kind this audit does not know.
fn severity_of(kind: &str) -> Option<Severity> {
    match kind {
        "FormModelContextMissingToolName"
        | "FormModelContextMissingToolDescription"
        | "FormModelContextRequiredParameterMissingName" => Some(Severity::Error),
        "FormModelContextParameterMissingTitleAndDescription"
        | "FormModelContextParameterMissingName" => Some(Severity::Warning),
        _ => None,
    }
}

/// Sort key: errors first. An unknown kind sorts with the errors, as the source's default does,
/// but does not fail the audit.
fn severity_rank(kind: &str) -> u8 {
    match severity_of(kind) {
        Some(Severity::Warning) => 2,
        _ => 1,
    }
}

/// The message for one issue. Known kinds get this crate's wording; an unknown kind shows its
/// detail as the engine reported it.
fn issue_text(issue: &IssueEntry) -> String {
    match issue.kind.as_str() {
        "FormModelContextMissingToolName" => {
            "The form has no tool name. Add the toolname attribute to name the tool.".to_string()
        }
        "FormModelContextMissingToolDescription" => {
            "The form has no tool description. Add the tooldescription attribute.".to_string()
        }
        "FormModelContextRequiredParameterMissingName" => {
            "A required field has no name attribute, so its parameter cannot be named.".to_string()
        }
        "FormModelContextParameterMissingTitleAndDescription" => {
            "A field has no title or description to tell an agent what to enter.".to_string()
        }
        "FormModelContextParameterMissingName" => {
            "An optional field has no name attribute, so its parameter cannot be named.".to_string()
        }
        _ => issue.detail.clone(),
    }
}
