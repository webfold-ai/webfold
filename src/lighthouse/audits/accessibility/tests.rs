//! Offline tests of the accessibility group: the axe lookup order, the manual results and the
//! registry against `config::categories()`.

use super::AUDITS;
use crate::lighthouse::artifacts::{Accessibility, Artifacts, AxeNode, AxeRuleResult};
use crate::lighthouse::config;
use crate::lighthouse::lantern::Metrics;
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode, Settings};
use crate::seo_audit::SiteInputs;

/// Runs the registered audit `id` against `artifacts`.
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

fn rule(id: &str, nodes: Vec<AxeNode>) -> AxeRuleResult {
    AxeRuleResult {
        id: id.to_string(),
        impact: Some("critical"),
        tags: vec!["wcag2a", "wcag111"],
        nodes,
        ..Default::default()
    }
}

fn node(selector: &str, explanation: &str) -> AxeNode {
    AxeNode {
        selector: selector.to_string(),
        snippet: format!("<{selector}>"),
        explanation: explanation.to_string(),
        related: Vec::new(),
    }
}

/// An axe run that ran, with the given lists filled in.
fn artifacts_with(acc: Accessibility) -> Artifacts {
    Artifacts {
        accessibility: Accessibility {
            version: "webfold-axe/1".to_string(),
            ..acc
        },
        ..Artifacts::default()
    }
}

#[test]
fn violation_scores_zero_and_lists_the_nodes() {
    let artifacts = artifacts_with(Accessibility {
        violations: vec![rule(
            "image-alt",
            vec![node("img.hero", "Image has no alt attribute")],
        )],
        ..Accessibility::default()
    });
    let result = run("image-alt", &artifacts);
    assert_eq!(result.score, Some(0.0));
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Binary);
    let details = result.details.expect("a table of the failing nodes");
    assert_eq!(details["type"], "table");
    assert_eq!(details["items"][0]["node"]["type"], "node");
    assert_eq!(details["items"][0]["node"]["selector"], "img.hero");
    assert_eq!(
        details["items"][0]["node"]["explanation"],
        "Image has no alt attribute"
    );
    assert_eq!(details["debugData"]["impact"], "critical");
}

#[test]
fn pass_scores_one_with_an_empty_table() {
    let artifacts = artifacts_with(Accessibility {
        passes: vec!["button-name".to_string()],
        ..Accessibility::default()
    });
    let result = run("button-name", &artifacts);
    assert_eq!(result.score, Some(1.0));
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Binary);
    let details = result.details.expect("a table");
    assert_eq!(details["items"].as_array().map(Vec::len), Some(0));
}

#[test]
fn not_applicable_has_no_score() {
    let artifacts = artifacts_with(Accessibility {
        not_applicable: vec!["aria-hidden-body".to_string()],
        ..Accessibility::default()
    });
    let result = run("aria-hidden-body", &artifacts);
    assert_eq!(result.score, None);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::NotApplicable);
    assert_eq!(result.error_message, None);
}

#[test]
fn rule_missing_from_every_list_is_an_error() {
    let artifacts = artifacts_with(Accessibility {
        passes: vec!["image-alt".to_string()],
        ..Accessibility::default()
    });
    let result = run("link-name", &artifacts);
    assert_eq!(result.score, None);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Error);
    assert_eq!(
        result.error_message.as_deref(),
        Some("rule link-name did not run")
    );
}

#[test]
fn no_accessibility_run_is_an_error_for_every_audit() {
    let result = run("color-contrast", &Artifacts::default());
    assert_eq!(result.score, None);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Error);
    assert!(result
        .error_message
        .as_deref()
        .is_some_and(|m| m.starts_with("no accessibility run")));
}

#[test]
fn incomplete_does_not_fail_a_binary_audit_but_is_warned() {
    let artifacts = artifacts_with(Accessibility {
        incomplete: vec![rule("label", vec![node("input#q", "cannot tell")])],
        ..Accessibility::default()
    });
    let result = run("label", &artifacts);
    assert_eq!(result.score, Some(1.0));
    assert_eq!(result.warnings.len(), 1);
    let details = result.details.expect("a table");
    assert_eq!(details["items"].as_array().map(Vec::len), Some(0));
}

#[test]
fn incomplete_fails_an_informative_audit_and_passing_is_not_applicable() {
    let failing = artifacts_with(Accessibility {
        incomplete: vec![rule(
            "duplicate-id-aria",
            vec![node("#main", "id used by aria-labelledby is repeated")],
        )],
        ..Accessibility::default()
    });
    let result = run("duplicate-id-aria", &failing);
    assert_eq!(result.score, Some(0.0));
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Informative);
    let details = result.details.expect("a table");
    assert_eq!(details["items"][0]["node"]["selector"], "#main");

    let passing = artifacts_with(Accessibility {
        passes: vec!["duplicate-id-aria".to_string()],
        ..Accessibility::default()
    });
    let result = run("duplicate-id-aria", &passing);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::NotApplicable);
}

#[test]
fn manual_audit_has_no_score_without_a_page() {
    let artifacts = artifacts_with(Accessibility::default());
    let result = run("logical-tab-order", &artifacts);
    assert_eq!(result.score, None);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Manual);
    assert!(result.details.is_none());
}

#[test]
fn every_accessibility_ref_is_registered_once() {
    let category = config::categories()
        .iter()
        .find(|c| c.id == "accessibility")
        .expect("the accessibility category exists");
    let mut seen = std::collections::BTreeSet::new();
    for def in AUDITS {
        assert!(seen.insert(def.id), "audit {} is registered twice", def.id);
    }
    assert_eq!(AUDITS.len(), category.audit_refs.len());
    for r in category.audit_refs {
        assert!(
            AUDITS.iter().any(|d| d.id == r.id),
            "accessibility audit {} has no registered AuditDef",
            r.id
        );
    }
}
