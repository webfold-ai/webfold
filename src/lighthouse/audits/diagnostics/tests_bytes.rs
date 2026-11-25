//! Offline tests of the byte-efficiency audits: each fails and passes on hand-built artifacts, and
//! each reports an error when the fact it needs was not gathered.

use crate::lighthouse::artifacts::{facts, Gap};
use crate::lighthouse::artifacts::{ResourceType, ScriptArtifact, StylesheetArtifact};
use crate::lighthouse::ScoreDisplayMode;

use super::tests::{page, request, rows, run};

/// A stylesheet of indented rules: most of its bytes are whitespace, so minification saves a lot.
fn heavy_css() -> String {
    "a {\n      color: red;\n   }\n".repeat(2000)
}

fn inline_sheet(content: &str) -> StylesheetArtifact {
    StylesheetArtifact {
        inline: true,
        content: Some(content.to_string()),
        resource_size: content.len() as u64,
        ..StylesheetArtifact::default()
    }
}

/// A script of indented statements, so most of its bytes are whitespace.
fn heavy_js() -> String {
    "function  a ( b ) {\n    return b + 1 ;\n}\n".repeat(1000)
}

fn script(url: &str, content: &str) -> ScriptArtifact {
    ScriptArtifact {
        url: url.to_string(),
        content: Some(content.to_string()),
        length: content.chars().count() as u64,
        resource_size: content.len() as u64,
        ..ScriptArtifact::default()
    }
}

#[test]
fn unminified_css_fails_on_a_whitespace_heavy_sheet() {
    let artifacts = page(|a| a.stylesheets.push(inline_sheet(&heavy_css())));
    let result = run("unminified-css", &artifacts);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::MetricSavings);
    assert_eq!(
        result.score,
        Some(0.5),
        "a failing audit with no saving scores 0.5"
    );
    assert_eq!(rows(&result), 1);
    let wasted = result
        .details
        .as_ref()
        .map(|d| d["items"][0]["wastedBytes"].clone());
    assert!(wasted.and_then(|w| w.as_u64()).is_some_and(|w| w >= 2048));
    assert!(result.modelled);
}

#[test]
fn unminified_css_passes_on_a_minified_sheet() {
    let minified = "a{color:red}".repeat(100);
    let artifacts = page(|a| a.stylesheets.push(inline_sheet(&minified)));
    let result = run("unminified-css", &artifacts);
    assert_eq!(result.score, Some(1.0));
    assert_eq!(rows(&result), 0);
}

#[test]
fn unminified_css_errors_when_no_sheet_text_was_kept() {
    let artifacts = page(|a| {
        a.stylesheets.push(StylesheetArtifact {
            url: "https://example.com/a.css".to_string(),
            content: None,
            ..StylesheetArtifact::default()
        });
    });
    let result = run("unminified-css", &artifacts);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Error);
    assert!(result
        .error_message
        .unwrap_or_default()
        .contains("not gathered"));
}

#[test]
fn unminified_css_simulates_a_saving_for_a_sheet_with_a_request() {
    let url = "https://example.com/a.css";
    let artifacts = page(|a| {
        a.network_requests
            .push(request(url, ResourceType::Stylesheet, 20_000, 60_000));
        a.stylesheets.push(StylesheetArtifact {
            url: url.to_string(),
            content: Some(heavy_css()),
            resource_size: 60_000,
            transfer_size: 20_000,
            ..StylesheetArtifact::default()
        });
    });
    let result = run("unminified-css", &artifacts);
    // The sheet's own request carries the wasted bytes, so the simulation runs on it: its figure is
    // a non-negative time, and the metric savings name FCP and LCP.
    assert!(result.numeric_value.is_some_and(|v| v >= 0.0));
    let keys: Vec<&str> = result.metric_savings.iter().map(|(k, _)| *k).collect();
    assert_eq!(keys, ["FCP", "LCP"]);
}

#[test]
fn unminified_javascript_fails_on_a_whitespace_heavy_script() {
    let artifacts = page(|a| {
        a.scripts
            .push(script("https://example.com/app.js", &heavy_js()))
    });
    let result = run("unminified-javascript", &artifacts);
    assert_eq!(result.score, Some(0.5));
    assert_eq!(rows(&result), 1);
}

#[test]
fn unminified_javascript_passes_on_a_dense_script() {
    let dense = "var a=1;".repeat(100);
    let artifacts = page(|a| a.scripts.push(script("https://example.com/app.js", &dense)));
    let result = run("unminified-javascript", &artifacts);
    assert_eq!(result.score, Some(1.0));
    assert_eq!(rows(&result), 0);
}

#[test]
fn unminified_javascript_leaves_out_a_script_kept_only_in_part() {
    let mut cut = script("https://example.com/app.js", &heavy_js());
    cut.length += 10;
    let artifacts = page(|a| a.scripts.push(cut));
    let result = run("unminified-javascript", &artifacts);
    assert_eq!(result.score, Some(1.0));
    assert!(result
        .warnings
        .iter()
        .any(|w| w.contains("kept only in part")));
}

#[test]
fn unused_css_rules_fails_when_most_of_a_large_sheet_is_unused() {
    let content = "a{color:red}".repeat(10_000);
    let artifacts = page(|a| {
        a.stylesheets.push(StylesheetArtifact {
            url: "https://example.com/a.css".to_string(),
            content: Some(content.clone()),
            unused_bytes: Some(content.len() as u64 - 1000),
            resource_size: content.len() as u64,
            ..StylesheetArtifact::default()
        });
    });
    let result = run("unused-css-rules", &artifacts);
    assert_eq!(result.score, Some(0.5));
    assert_eq!(rows(&result), 1);
}

#[test]
fn unused_css_rules_passes_when_every_rule_is_used() {
    let content = "a{color:red}".repeat(10_000);
    let artifacts = page(|a| {
        a.stylesheets.push(StylesheetArtifact {
            url: "https://example.com/a.css".to_string(),
            content: Some(content.clone()),
            unused_bytes: Some(0),
            resource_size: content.len() as u64,
            ..StylesheetArtifact::default()
        });
    });
    let result = run("unused-css-rules", &artifacts);
    assert_eq!(result.score, Some(1.0));
}

#[test]
fn unused_css_rules_errors_without_rule_usage() {
    let artifacts = page(|a| a.stylesheets.push(inline_sheet("a{}")));
    let result = run("unused-css-rules", &artifacts);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Error);
    assert!(result
        .error_message
        .unwrap_or_default()
        .contains("CSSUsage"));
}

fn js_with_coverage(url: &str, executed: u64, size: u64) -> ScriptArtifact {
    ScriptArtifact {
        url: url.to_string(),
        executed_bytes: Some(executed),
        resource_size: size,
        ..ScriptArtifact::default()
    }
}

#[test]
fn unused_javascript_fails_when_most_of_a_script_never_ran() {
    let artifacts = page(|a| {
        a.scripts.push(js_with_coverage(
            "https://example.com/app.js",
            10_000,
            100_000,
        ))
    });
    let result = run("unused-javascript", &artifacts);
    assert_eq!(result.score, Some(0.5));
    assert_eq!(rows(&result), 1);
}

#[test]
fn unused_javascript_passes_when_almost_all_of_a_script_ran() {
    let artifacts = page(|a| {
        a.scripts.push(js_with_coverage(
            "https://example.com/app.js",
            99_000,
            100_000,
        ))
    });
    let result = run("unused-javascript", &artifacts);
    assert_eq!(result.score, Some(1.0));
    assert_eq!(rows(&result), 0);
}

#[test]
fn unused_javascript_errors_when_no_script_has_coverage() {
    let artifacts = page(|a| {
        a.scripts.push(ScriptArtifact {
            url: "https://example.com/app.js".to_string(),
            resource_size: 100_000,
            ..ScriptArtifact::default()
        });
    });
    let result = run("unused-javascript", &artifacts);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Error);
    assert!(result.error_message.unwrap_or_default().contains("JsUsage"));
}

#[test]
fn unused_javascript_errors_when_the_coverage_gap_is_named() {
    let artifacts = page(|a| {
        a.scripts
            .push(js_with_coverage("https://example.com/app.js", 1, 2));
        a.gaps.push(Gap::new(
            facts::JS_EVALUATION,
            "the engine reports no function coverage",
        ));
    });
    let result = run("unused-javascript", &artifacts);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Error);
}

#[test]
fn total_byte_weight_fails_on_a_heavy_page() {
    let artifacts = page(|a| {
        a.network_requests.push(request(
            "https://example.com/big.js",
            ResourceType::Script,
            5_000_000,
            5_000_000,
        ));
    });
    let result = run("total-byte-weight", &artifacts);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::MetricSavings);
    assert_eq!(result.score, Some(0.5));
    assert_eq!(result.numeric_value, Some(5_000_000.0));
    assert_eq!(result.numeric_unit, Some("byte"));
    assert_eq!(rows(&result), 1);
}

#[test]
fn total_byte_weight_passes_on_a_light_page() {
    let artifacts = page(|a| {
        a.network_requests.push(request(
            "https://example.com/small.js",
            ResourceType::Script,
            100_000,
            100_000,
        ));
    });
    let result = run("total-byte-weight", &artifacts);
    assert_eq!(result.score, Some(1.0));
}
