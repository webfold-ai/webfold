//! Offline tests of the agentic group: each audit fails, passes, or is not applicable or in error,
//! and the registry matches `config::categories()`.

use super::AUDITS;
use crate::lighthouse::artifacts::{facts, Gap};
use crate::lighthouse::artifacts::{
    Accessibility, Artifacts, AxeNode, AxeRuleResult, FetchedText, IssueEntry, LinkElement, WebMcp,
    WebMcpForm, WebMcpTool,
};
use crate::lighthouse::config;
use crate::lighthouse::lantern::Metrics;
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode, Settings};
use crate::seo_audit::SiteInputs;

fn run(id: &str, artifacts: &Artifacts) -> AuditResult {
    let settings = Settings::default();
    let metrics = Metrics::default();
    let inputs = SiteInputs::default();
    let cx = AuditCx {
        artifacts,
        settings: &settings,
        metrics: &metrics,
        inputs: &inputs,
        findings: &[],
    };
    let def = AUDITS
        .iter()
        .find(|d| d.id == id)
        .expect("the audit is registered");
    (def.run)(&cx)
}

fn rows(result: &AuditResult) -> usize {
    result
        .details
        .as_ref()
        .and_then(|d| d["items"].as_array().map(Vec::len))
        .unwrap_or(0)
}

fn with(f: impl FnOnce(&mut Artifacts)) -> Artifacts {
    let mut artifacts = Artifacts::default();
    f(&mut artifacts);
    artifacts
}

fn axe_run(violations: Vec<AxeRuleResult>) -> Accessibility {
    Accessibility {
        version: "webfold-axe/1".to_string(),
        violations,
        ..Accessibility::default()
    }
}

fn violation(id: &str, selector: &str) -> AxeRuleResult {
    AxeRuleResult {
        id: id.to_string(),
        impact: Some("serious"),
        tags: vec!["wcag2a"],
        nodes: vec![AxeNode {
            selector: selector.to_string(),
            snippet: format!("<{selector}>"),
            explanation: "missing name".to_string(),
            related: Vec::new(),
        }],
        ..Default::default()
    }
}

fn text(content: &str, status: u16) -> FetchedText {
    FetchedText {
        status,
        content: Some(content.to_string()),
        content_type: Some("text/plain".to_string()),
        url: "https://example.com/llms.txt".to_string(),
        error: None,
    }
}

const GOOD_LLMS: &str =
    "# Example site\n\nA short guide to the site.\n\n- [Docs](https://example.com/docs) for the docs.\n";

// ── agent-accessibility-tree ─────────────────────────────────────────────────────────────

#[test]
fn accessibility_tree_fails_on_a_target_rule_violation() {
    let artifacts = with(|a| {
        a.accessibility = axe_run(vec![violation("button-name", "button.menu")]);
    });
    let result = run("agent-accessibility-tree", &artifacts);
    assert_eq!(result.score, Some(0.0));
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Binary);
    let details = result.details.expect("a list of failed checks");
    assert_eq!(details["type"], "list");
    assert_eq!(
        details["items"][0]["value"]["items"][0]["node"]["selector"],
        "button.menu"
    );
}

#[test]
fn accessibility_tree_passes_when_only_other_rules_fail() {
    let artifacts = with(|a| {
        a.accessibility = axe_run(vec![violation("color-contrast", "p.note")]);
    });
    let result = run("agent-accessibility-tree", &artifacts);
    assert_eq!(result.score, Some(1.0));
    assert_eq!(result.display_value.as_deref(), Some("All audits passed"));
    assert!(result.details.is_none());
}

#[test]
fn accessibility_tree_is_an_error_without_an_axe_run() {
    let result = run("agent-accessibility-tree", &Artifacts::default());
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Error);
    assert_eq!(result.score, None);
}

// ── webmcp-registered-tools ──────────────────────────────────────────────────────────────

fn tool(name: &str, source: &'static str) -> WebMcpTool {
    WebMcpTool {
        name: name.to_string(),
        description: Some("does a thing".to_string()),
        input_schema: Some(serde_json::json!({"type": "object"})),
        source,
        selector: Some("form#search".to_string()),
    }
}

#[test]
fn registered_tools_lists_tools_and_warns_above_forty() {
    let tools: Vec<WebMcpTool> = (0..41).map(|i| tool(&format!("t{i}"), "script")).collect();
    let artifacts = with(|a| {
        a.web_mcp = WebMcp {
            tools,
            ..WebMcp::default()
        }
    });
    let result = run("webmcp-registered-tools", &artifacts);
    assert_eq!(result.score, Some(1.0));
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Informative);
    assert!(result.details.is_some());
    assert_eq!(result.warnings.len(), 1);
}

#[test]
fn registered_tools_without_tools_has_no_details_and_scores_one() {
    let result = run("webmcp-registered-tools", &Artifacts::default());
    assert_eq!(result.score, Some(1.0));
    assert!(result.details.is_none());
    assert!(result.warnings.is_empty());
}

#[test]
fn webmcp_facts_not_gathered_are_an_error() {
    let artifacts = with(|a| {
        a.gaps
            .push(Gap::new(facts::WEBMCP_TOOLS, "the engine reports no tools"));
        a.gaps.push(Gap::new(
            facts::WEBMCP_FORMS,
            "the layout collector did not run",
        ));
    });
    for id in [
        "webmcp-registered-tools",
        "webmcp-form-coverage",
        "webmcp-schema-validity",
    ] {
        let result = run(id, &artifacts);
        assert_eq!(result.score_display_mode, ScoreDisplayMode::Error, "{id}");
        assert!(result.error_message.is_some(), "{id}");
    }
}

// ── webmcp-form-coverage ─────────────────────────────────────────────────────────────────

fn form(selector: &str, name: Option<&str>, description: Option<&str>) -> WebMcpForm {
    WebMcpForm {
        selector: selector.to_string(),
        snippet: format!("<form id={selector}>"),
        tool_name: name.map(str::to_string),
        tool_description: description.map(str::to_string),
        field_count: 2,
    }
}

#[test]
fn form_coverage_counts_forms_without_a_tool() {
    let artifacts = with(|a| {
        a.web_mcp.forms = vec![
            form("#login", None, None),
            form("#search", Some("search"), None),
        ];
    });
    let result = run("webmcp-form-coverage", &artifacts);
    assert_eq!(result.score, Some(1.0));
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Informative);
    assert_eq!(
        result.display_value.as_deref(),
        Some("1 form missing annotations")
    );
    assert_eq!(
        result.details.expect("a table")["items"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
}

#[test]
fn form_coverage_passes_when_every_form_is_annotated() {
    let artifacts = with(|a| {
        a.web_mcp.forms = vec![
            form("#a", Some("a"), None),
            form("#b", None, Some("does b")),
        ];
    });
    let result = run("webmcp-form-coverage", &artifacts);
    assert_eq!(result.score, Some(1.0));
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Binary);
}

#[test]
fn form_coverage_without_forms_is_not_applicable() {
    let result = run("webmcp-form-coverage", &Artifacts::default());
    assert_eq!(result.score_display_mode, ScoreDisplayMode::NotApplicable);
    assert_eq!(result.score, None);
    assert_eq!(result.error_message, None);
}

// ── webmcp-schema-validity ───────────────────────────────────────────────────────────────

fn issue(kind: &str, url: &str) -> IssueEntry {
    IssueEntry {
        kind: kind.to_string(),
        url: Some(url.to_string()),
        detail: String::new(),
        ..Default::default()
    }
}

#[test]
fn schema_validity_is_zero_with_an_error_issue() {
    let artifacts = with(|a| {
        a.web_mcp.tools = vec![tool("search", "form")];
        a.web_mcp.schema_issues = vec![issue("FormModelContextMissingToolName", "form#s")];
    });
    let result = run("webmcp-schema-validity", &artifacts);
    assert_eq!(result.score, Some(0.0));
    assert!(result.details.expect("a table")["items"][0]["issue"]
        .as_str()
        .is_some());
}

#[test]
fn schema_validity_is_half_with_only_warnings() {
    let artifacts = with(|a| {
        a.web_mcp.tools = vec![tool("search", "form")];
        a.web_mcp.schema_issues = vec![issue("FormModelContextParameterMissingName", "input#q")];
    });
    assert_eq!(run("webmcp-schema-validity", &artifacts).score, Some(0.5));
}

#[test]
fn schema_validity_is_one_when_clean_and_not_applicable_without_tools() {
    let clean = with(|a| a.web_mcp.tools = vec![tool("search", "form")]);
    assert_eq!(run("webmcp-schema-validity", &clean).score, Some(1.0));
    let none = run("webmcp-schema-validity", &Artifacts::default());
    assert_eq!(none.score_display_mode, ScoreDisplayMode::NotApplicable);
}

// ── llms-txt ─────────────────────────────────────────────────────────────────────────────

#[test]
fn llms_txt_passes_a_heading_and_a_link() {
    let artifacts = with(|a| a.llms_txt = text(GOOD_LLMS, 200));
    let result = run("llms-txt", &artifacts);
    assert_eq!(result.score, Some(1.0));
    assert!(result.details.is_none());
}

#[test]
fn llms_txt_fails_without_heading_or_link() {
    let body =
        "Just some plain prose with no heading and no link, long enough to pass the length check.";
    let artifacts = with(|a| a.llms_txt = text(body, 200));
    let result = run("llms-txt", &artifacts);
    assert_eq!(result.score, Some(0.0));
    assert_eq!(
        result.details.expect("a table")["items"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );
}

#[test]
fn llms_txt_client_error_is_not_applicable() {
    let artifacts = with(|a| {
        a.llms_txt = FetchedText {
            status: 404,
            ..FetchedText::default()
        }
    });
    let result = run("llms-txt", &artifacts);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::NotApplicable);
}

#[test]
fn llms_txt_server_error_fails() {
    let artifacts = with(|a| {
        a.llms_txt = FetchedText {
            status: 503,
            ..FetchedText::default()
        }
    });
    let result = run("llms-txt", &artifacts);
    assert_eq!(result.score, Some(0.0));
    assert_eq!(
        result.display_value.as_deref(),
        Some("Failed with HTTP status 503")
    );
}

#[test]
fn llms_txt_not_requested_is_an_error_not_a_pass_or_fail() {
    let result = run("llms-txt", &Artifacts::default());
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Error);
    assert_eq!(result.score, None);
}

// ── ard-schema ───────────────────────────────────────────────────────────────────────────

#[test]
fn ard_schema_not_gathered_is_an_error() {
    let result = run("ard-schema", &Artifacts::default());
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Error);
}

const GOOD_ARD: &str = r#"{"entries": [{
    "identifier": "urn:air:acme.example:agents:support-bot",
    "displayName": "Support bot",
    "type": "application/json",
    "url": "https://acme.example/support.json",
    "representativeQueries": ["order status", "refund"]
}]}"#;

fn ard(status: u16, content: Option<&str>) -> FetchedText {
    FetchedText {
        status,
        content: content.map(str::to_string),
        content_type: Some("application/json".to_string()),
        url: "https://site.test/.well-known/ard.json".to_string(),
        error: None,
    }
}

#[test]
fn ard_schema_malformed_json_fails_with_a_row() {
    let artifacts = with(|a| a.agent_resource_discovery = Some(ard(200, Some("{ not json"))));
    let result = run("ard-schema", &artifacts);
    assert_eq!(result.score, Some(0.0));
    assert_eq!(rows(&result), 1);
}

#[test]
fn ard_schema_missing_entries_fails() {
    let artifacts = with(|a| a.agent_resource_discovery = Some(ard(200, Some("{\"other\": []}"))));
    let result = run("ard-schema", &artifacts);
    assert_eq!(result.score, Some(0.0));
    assert!(result.details.is_some());
}

#[test]
fn ard_schema_a_valid_manifest_scores_one() {
    let artifacts = with(|a| a.agent_resource_discovery = Some(ard(200, Some(GOOD_ARD))));
    let result = run("ard-schema", &artifacts);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Numeric);
    assert_eq!(result.score, Some(1.0));
}

#[test]
fn ard_schema_a_warning_only_manifest_scores_point_nine() {
    let no_queries = GOOD_ARD.replace(
        "\"representativeQueries\": [\"order status\", \"refund\"]",
        "\"description\": \"x\"",
    );
    let artifacts = with(|a| a.agent_resource_discovery = Some(ard(200, Some(&no_queries))));
    assert_eq!(run("ard-schema", &artifacts).score, Some(0.9));
}

#[test]
fn ard_schema_server_error_fails() {
    let artifacts = with(|a| a.agent_resource_discovery = Some(ard(500, None)));
    assert_eq!(run("ard-schema", &artifacts).score, Some(0.0));
}

#[test]
fn ard_schema_client_error_without_a_signal_is_not_applicable() {
    let artifacts = with(|a| a.agent_resource_discovery = Some(ard(404, None)));
    assert_eq!(
        run("ard-schema", &artifacts).score_display_mode,
        ScoreDisplayMode::NotApplicable
    );
}

#[test]
fn ard_schema_client_error_with_a_robots_agentmap_fails() {
    let artifacts = with(|a| {
        a.robots_txt = text("User-agent: *\nAgentmap: https://site.test/ard.json\n", 200);
        a.agent_resource_discovery = Some(ard(404, None));
    });
    let result = run("ard-schema", &artifacts);
    assert_eq!(result.score, Some(0.0));
}

#[test]
fn ard_schema_client_error_with_a_rel_ard_link_fails() {
    let artifacts = with(|a| {
        a.link_elements = vec![LinkElement {
            rel: "alternate ard".to_string(),
            ..LinkElement::default()
        }];
        a.agent_resource_discovery = Some(ard(404, None));
    });
    assert_eq!(run("ard-schema", &artifacts).score, Some(0.0));
}

// ── registry ─────────────────────────────────────────────────────────────────────────────

#[test]
fn every_agentic_ref_is_registered_once() {
    let category = config::categories()
        .iter()
        .find(|c| c.id == "agentic-browsing")
        .expect("the agentic category exists");
    let all = crate::lighthouse::audits::all();
    for r in category.audit_refs {
        // Shared with the performance group: registered there, not here.
        if r.id == "cumulative-layout-shift" {
            continue;
        }
        let count = all.iter().filter(|d| d.id == r.id).count();
        assert_eq!(
            count, 1,
            "agentic audit {} is registered {count} times",
            r.id
        );
    }
}
