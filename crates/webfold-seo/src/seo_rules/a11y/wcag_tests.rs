//! Tests for the engine bridge (`wcag`), the layout-fact rules (`layout_facts`) and the markup
//! fallback (`autocomplete`). They run offline on hand-built layout facts.

use super::rules::Concept;
use super::wcag::{engine_check_for, same_check, ENGINE_CODES, PER_RULE_CAP};
use super::{page_checks, COVERAGE};
use crate::seo::SignalSeverity;
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};
use crate::seo_probe::layoutfacts::{A11yFact, CssFacts, ElementFact, LayoutFacts, Rect};
use crate::seo_rules::Probes;

const URL: &str = "https://example.com/page";

fn page(html: &str) -> CrawledPage {
    CrawledPage {
        url: URL.to_string(),
        status: 200,
        html: html.to_string(),
        ..Default::default()
    }
}

/// Layout facts as the collector writes them when the engine ran.
fn layout() -> LayoutFacts {
    LayoutFacts {
        a11y_rules_run: vec!["contrast-minimum".to_string()],
        ..Default::default()
    }
}

fn site(html: &str, layout: Option<LayoutFacts>) -> SiteInputs {
    SiteInputs {
        pages: vec![page(html)],
        probes: Probes {
            layout: layout.into_iter().collect(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn run(inputs: &SiteInputs) -> Vec<Finding> {
    page_checks(inputs, &inputs.pages[0], true)
}

fn count(findings: &[Finding], code: &str) -> usize {
    findings.iter().filter(|f| f.code == code).count()
}

fn fact(
    rule: &str,
    severity: &str,
    confidence: &str,
    selector: &str,
    el: Option<usize>,
) -> A11yFact {
    A11yFact {
        rule: rule.to_string(),
        sc: "1.4.3".to_string(),
        level: "AA".to_string(),
        severity: severity.to_string(),
        confidence: confidence.to_string(),
        selector: selector.to_string(),
        message: "engine message".to_string(),
        el_idx: el,
    }
}

fn with_a11y(facts: Vec<A11yFact>) -> LayoutFacts {
    LayoutFacts {
        a11y: facts,
        ..layout()
    }
}

fn text_el(selector: &str, color: &str, is_link: bool) -> ElementFact {
    ElementFact {
        selector: selector.to_string(),
        color: Some(color.to_string()),
        is_link,
        text_chars: 20,
        ..Default::default()
    }
}

#[test]
fn engine_table_matches_the_rule_catalog() {
    let engine: Vec<&str> = crate::a11y::rule_catalog().iter().map(|r| r.id).collect();
    let table: Vec<&str> = ENGINE_CODES.iter().map(|p| p.0).collect();
    assert_eq!(engine, table);
}

#[test]
fn engine_codes_are_unique_and_named() {
    let mut seen = std::collections::HashSet::new();
    for (_, code) in ENGINE_CODES {
        assert!(code.starts_with("A11Y_WCAG_"), "{code}");
        assert!(seen.insert(*code), "duplicate {code}");
    }
    assert_eq!(seen.len(), 23);
}

#[test]
fn serious_deterministic_engine_fact_is_a_scored_fail() {
    let l = with_a11y(vec![fact(
        "contrast-minimum",
        "serious",
        "deterministic",
        "p.x",
        Some(3),
    )]);
    let inputs = site("<p>x</p>", Some(l));
    let found = run(&inputs);
    let hits: Vec<&Finding> = found
        .iter()
        .filter(|f| f.code == "A11Y_WCAG_CONTRAST_MINIMUM")
        .collect();
    assert_eq!(hits.len(), 1);
    assert!(matches!(hits[0].severity, SignalSeverity::Fail));
    assert!(hits[0].penalized);
    assert!(hits[0].message.contains("1.4.3"));
    assert!(hits[0].message.contains("Level AA"));
    assert!(hits[0].message.contains("p.x"));
}

#[test]
fn advisory_or_minor_engine_fact_is_a_warn() {
    let l = with_a11y(vec![
        fact("keyboard", "serious", "advisory", "div", None),
        fact("reflow", "minor", "deterministic", "p", None),
    ]);
    let inputs = site("<p>x</p>", Some(l));
    let found = run(&inputs);
    let advisory = found
        .iter()
        .find(|f| f.code == "A11Y_WCAG_KEYBOARD")
        .expect("keyboard");
    assert!(matches!(advisory.severity, SignalSeverity::Warn));
    assert!(!advisory.penalized);
    let minor = found
        .iter()
        .find(|f| f.code == "A11Y_WCAG_REFLOW")
        .expect("reflow");
    assert!(matches!(minor.severity, SignalSeverity::Warn));
    assert!(minor.penalized);
}

#[test]
fn engine_findings_are_capped_and_the_last_says_how_many_more() {
    let facts: Vec<A11yFact> = (0..25)
        .map(|i| fact("reflow", "minor", "advisory", &format!("p.n{i}"), Some(i)))
        .collect();
    let inputs = site("<p>x</p>", Some(with_a11y(facts)));
    let found = run(&inputs);
    let hits: Vec<&Finding> = found
        .iter()
        .filter(|f| f.code == "A11Y_WCAG_REFLOW")
        .collect();
    assert_eq!(hits.len(), PER_RULE_CAP);
    assert!(hits
        .last()
        .expect("last")
        .message
        .contains("5 more not listed"));
    assert!(!hits[0].message.contains("more not listed"));
}

#[test]
fn contrast_enhanced_is_dropped_where_contrast_minimum_already_fails() {
    let l = with_a11y(vec![
        fact(
            "contrast-minimum",
            "serious",
            "deterministic",
            "p.a",
            Some(3),
        ),
        fact(
            "contrast-enhanced",
            "minor",
            "deterministic",
            "p.a",
            Some(3),
        ),
        fact(
            "contrast-enhanced",
            "minor",
            "deterministic",
            "p.b",
            Some(4),
        ),
    ]);
    let inputs = site("<p>x</p>", Some(l));
    let found = run(&inputs);
    assert_eq!(count(&found, "A11Y_WCAG_CONTRAST_ENHANCED"), 1);
}

#[test]
fn no_engine_codes_without_layout_facts_or_when_the_engine_did_not_run() {
    let with_error = LayoutFacts {
        error: Some("fetch failed".to_string()),
        ..layout()
    };
    let skipped = LayoutFacts::default();
    for l in [None, Some(with_error), Some(skipped)] {
        let found = run(&site("<p>x</p>", l));
        assert!(found.iter().all(|f| !f.code.starts_with("A11Y_WCAG_")));
    }
}

#[test]
fn markup_rows_fire_with_and_without_layout_facts() {
    let html = r#"<button></button><form><input type="text" name="q"></form>"#;
    let no_layout = run(&site(html, None));
    assert!(count(&no_layout, "A11Y_BUTTON_NAME") == 1);
    assert!(count(&no_layout, "A11Y_FORM_LABELS") == 1);

    let with_layout = run(&site(html, Some(layout())));
    assert_eq!(count(&with_layout, "A11Y_BUTTON_NAME"), 1);
    assert_eq!(count(&with_layout, "A11Y_ARIA_LABELS_BUTTONS"), 1);
    assert_eq!(count(&with_layout, "A11Y_FORM_LABELS"), 1);
}

#[test]
fn engine_finding_folds_into_the_markup_finding_for_the_same_problem() {
    let html = r#"<main><p id="a">x</p><p id="a">y</p></main>"#;
    let engine = with_a11y(vec![
        fact("duplicate-id", "serious", "deterministic", "p#a", Some(3)),
        fact("duplicate-id", "serious", "deterministic", "p#a", Some(4)),
    ]);
    let found = run(&site(html, Some(engine)));
    // The incumbent's code fires on a laid-out page, once, and carries the engine's code.
    assert_eq!(count(&found, "A11Y_DUPLICATE_ID"), 1);
    assert_eq!(count(&found, "A11Y_WCAG_DUPLICATE_ID"), 0);
    let kept = found
        .iter()
        .find(|f| f.code == "A11Y_DUPLICATE_ID")
        .unwrap();
    assert_eq!(kept.also, vec!["A11Y_WCAG_DUPLICATE_ID"]);
    assert_eq!(kept.severity, SignalSeverity::Fail);
    assert!(kept.penalized);
    assert!(kept.message.contains("Layout engine: WCAG"));
    assert!(kept.message.contains("and 1 more from the engine"));
    // Only one markup row takes the engine's findings; the others keep an empty `also`.
    assert_eq!(found.iter().filter(|f| !f.also.is_empty()).count(), 1);
}

#[test]
fn markup_finding_stands_when_the_engine_is_silent_and_the_engine_stands_alone_otherwise() {
    // No `main`: the engine has no rule for it (bypass-blocks passes a page with headings).
    let no_main = run(&site("<h1>Title</h1><div>x</div>", Some(layout())));
    assert_eq!(count(&no_main, "A11Y_MAIN_LANDMARK"), 1);

    // An engine finding with no markup finding for the same problem is reported under its code.
    let engine = with_a11y(vec![fact(
        "duplicate-id",
        "serious",
        "deterministic",
        "p#a",
        Some(3),
    )]);
    let alone = run(&site("<main><p>x</p></main>", Some(engine)));
    assert_eq!(count(&alone, "A11Y_WCAG_DUPLICATE_ID"), 1);
    assert_eq!(count(&alone, "A11Y_DUPLICATE_ID"), 0);
}

#[test]
fn concepts_map_to_the_engine_check_that_reports_the_same_problem() {
    for c in [
        Concept::SkipLink,
        Concept::TabindexPositive,
        Concept::FormLabel,
        Concept::MainLandmark,
    ] {
        assert!(engine_check_for(c).is_none(), "{c:?}");
    }
    assert_eq!(
        engine_check_for(Concept::DuplicateIdAll),
        Some(("duplicate-id", &[][..]))
    );
    // Every mapped rule is one the engine has.
    for &c in Concept::ALL {
        if let Some((rule, _)) = engine_check_for(c) {
            assert!(ENGINE_CODES.iter().any(|(r, _)| *r == rule), "{rule}");
        }
    }
    // A broad rule is matched by the check's wording, not by the rule id alone.
    assert!(same_check(
        Concept::ListStructure,
        "info-relationships",
        "WCAG 1.3.1 Level A (info-relationships, deterministic): <ul> has a <div> child that is not an <li> Selector: ul"
    ));
    assert!(!same_check(
        Concept::ListStructure,
        "info-relationships",
        "WCAG 1.3.1 Level A (info-relationships, advisory): Table looks like a data table but has no header cells (<th>) Selector: table"
    ));
    assert!(!same_check(
        Concept::ListStructure,
        "non-text-content",
        "child that is not an <li>"
    ));
}

#[test]
fn a_different_check_under_the_same_engine_rule_is_not_folded_away() {
    // Two defects under 1.3.1: a list with a non-li child (markup and engine both see it) and a data table without
    // header cells that only the engine reports here. The table finding must stay its own finding.
    let html = r#"<main><ul><div>x</div></ul><p>text</p></main>"#;
    let mut list = fact(
        "info-relationships",
        "serious",
        "deterministic",
        "ul > div",
        Some(3),
    );
    list.message = "<ul> has a <div> child that is not an <li>".to_string();
    let mut table = fact(
        "info-relationships",
        "moderate",
        "advisory",
        "table",
        Some(9),
    );
    table.message = "Table looks like a data table but has no header cells (<th>)".to_string();
    let found = run(&site(html, Some(with_a11y(vec![list, table]))));

    let kept = found
        .iter()
        .find(|f| f.also.contains(&"A11Y_WCAG_INFO_RELATIONSHIPS"))
        .expect("the list finding carries the engine's code");
    assert!(kept.message.contains("child that is not an <li>"));
    assert!(!kept.message.contains("Table looks like"));
    let alone: Vec<_> = found
        .iter()
        .filter(|f| f.code == "A11Y_WCAG_INFO_RELATIONSHIPS")
        .collect();
    assert_eq!(alone.len(), 1, "the table finding stands on its own");
    assert!(alone[0].message.contains("Table looks like a data table"));
}

#[test]
fn reduced_motion_fires_only_without_a_reduced_motion_query() {
    let animated = LayoutFacts {
        css: CssFacts {
            has_animation_or_transition: true,
            ..Default::default()
        },
        ..layout()
    };
    let found = run(&site("<p>x</p>", Some(animated)));
    let hit = found
        .iter()
        .find(|f| f.code == "A11Y_REDUCED_MOTION")
        .expect("reduced motion");
    assert!(!hit.penalized);

    let respects = LayoutFacts {
        css: CssFacts {
            has_animation_or_transition: true,
            has_reduced_motion_query: true,
            ..Default::default()
        },
        ..layout()
    };
    assert_eq!(
        count(
            &run(&site("<p>x</p>", Some(respects))),
            "A11Y_REDUCED_MOTION"
        ),
        0
    );
}

#[test]
fn outline_removal_is_reported_only_when_the_engine_is_silent_on_focus() {
    let removed = CssFacts {
        focus_outline_removed: vec!["a:focus".to_string()],
        ..Default::default()
    };
    let silent = LayoutFacts {
        css: removed.clone(),
        ..layout()
    };
    assert_eq!(
        count(
            &run(&site("<p>x</p>", Some(silent))),
            "A11Y_FOCUS_OUTLINE_REMOVED"
        ),
        1
    );

    let engine_flagged = LayoutFacts {
        css: removed,
        a11y: vec![fact("focus-visible", "serious", "deterministic", "a", None)],
        ..layout()
    };
    let found = run(&site("<p>x</p>", Some(engine_flagged)));
    assert_eq!(count(&found, "A11Y_FOCUS_OUTLINE_REMOVED"), 0);
    assert_eq!(count(&found, "A11Y_WCAG_FOCUS_VISIBLE"), 1);
}

fn target_el(selector: &str, mobile: (i64, i64, i64, i64)) -> ElementFact {
    let (x, y, w, h) = mobile;
    ElementFact {
        selector: selector.into(),
        is_link: true,
        mobile: Some(Rect { x, y, w, h }),
        ..Default::default()
    }
}

#[test]
fn target_size_is_decided_from_the_mobile_boxes_with_the_spacing_exception() {
    let crowded = LayoutFacts {
        elements: vec![
            target_el("a.one", (0, 0, 20, 20)),
            // One px from the first box: its 24 px spacing circle meets the first target.
            target_el("a.two", (21, 0, 20, 20)),
            // A 48 px target is never a 2.5.8 failure.
            target_el("a.big", (0, 100, 48, 48)),
            // Small but isolated: the spacing exception passes it.
            target_el("a.alone", (0, 300, 20, 20)),
        ],
        ..layout()
    };
    let found = run(&site("<p>x</p>", Some(crowded)));
    let sized: Vec<&Finding> = found
        .iter()
        .filter(|f| f.code == "A11Y_WCAG_TARGET_SIZE_MINIMUM")
        .collect();
    assert_eq!(
        sized.len(),
        2,
        "{:?}",
        found.iter().map(|f| f.code).collect::<Vec<_>>()
    );
    assert!(sized
        .iter()
        .all(|f| !f.penalized && f.message.contains("modelled")));
    assert!(sized.iter().any(|f| f.message.contains("a.one")));
    assert!(sized.iter().any(|f| f.message.contains("a.two")));
}

#[test]
fn target_size_is_not_reported_without_layout_facts() {
    let found = run(&site("<a href=\"/\">x</a>", None));
    assert_eq!(count(&found, "A11Y_WCAG_TARGET_SIZE_MINIMUM"), 0);
}

#[test]
fn mobile_tap_targets_skip_selectors_already_sized() {
    let l = LayoutFacts {
        elements: vec![
            // Crowded at 20x20, so the target-size finding already names it.
            target_el("a.x", (0, 0, 20, 20)),
            target_el("a.y", (21, 0, 20, 20)),
        ],
        tap_targets_small_mobile: vec!["a.x (20x20)".to_string(), "button.y (30x30)".to_string()],
        ..layout()
    };
    let found = run(&site("<p>x</p>", Some(l)));
    let taps: Vec<&Finding> = found
        .iter()
        .filter(|f| f.code == "A11Y_TAP_TARGETS_SMALL")
        .collect();
    assert_eq!(taps.len(), 1);
    assert!(taps[0].message.contains("button.y"));
    assert!(!taps[0].penalized);
}

#[test]
fn link_colour_in_text_is_flagged_when_underlines_are_removed() {
    let link_low = LayoutFacts {
        elements: vec![
            text_el("html > body > p", "#ffffff", false),
            text_el("html > body > p > a", "#f0f0f0", true),
        ],
        css: CssFacts {
            link_decoration_removed: true,
            ..Default::default()
        },
        ..layout()
    };
    let found = run(&site("<p>x</p>", Some(link_low)));
    assert_eq!(count(&found, "A11Y_LINK_IN_TEXT_BLOCK"), 1);

    let link_ok = LayoutFacts {
        elements: vec![
            text_el("html > body > p", "#ffffff", false),
            text_el("html > body > p > a", "#0000ee", true),
        ],
        css: CssFacts {
            link_decoration_removed: true,
            ..Default::default()
        },
        ..layout()
    };
    assert_eq!(
        count(
            &run(&site("<p>x</p>", Some(link_ok))),
            "A11Y_LINK_IN_TEXT_BLOCK"
        ),
        0
    );

    let underlined = LayoutFacts {
        elements: vec![
            text_el("html > body > p", "#ffffff", false),
            text_el("html > body > p > a", "#f0f0f0", true),
        ],
        ..layout()
    };
    assert_eq!(
        count(
            &run(&site("<p>x</p>", Some(underlined))),
            "A11Y_LINK_IN_TEXT_BLOCK"
        ),
        0
    );
}

#[test]
fn invalid_autocomplete_token_is_reported_by_markup_only_without_the_engine() {
    let html = r#"<input type="text" autocomplete="bogus-token"><input type="email" autocomplete="email">"#;
    let no_layout = run(&site(html, None));
    assert_eq!(count(&no_layout, "A11Y_WCAG_IDENTIFY_INPUT_PURPOSE"), 1);

    let with_layout = run(&site(html, Some(layout())));
    assert_eq!(count(&with_layout, "A11Y_WCAG_IDENTIFY_INPUT_PURPOSE"), 0);
}

#[test]
fn incumbents_claim_the_codes_of_the_checks_they_describe() {
    let expected = [
        ("seomator:a11y-color-contrast", "A11Y_WCAG_CONTRAST_MINIMUM"),
        (
            "squirrelscan:accessibility/color-contrast",
            "A11Y_WCAG_CONTRAST_MINIMUM",
        ),
        (
            "squirrelscan:accessibility/focus-visible",
            "A11Y_WCAG_FOCUS_VISIBLE",
        ),
        (
            "squirrelscan:accessibility/reduced-motion",
            "A11Y_REDUCED_MOTION",
        ),
        (
            "squirrelscan:accessibility/link-in-text-block",
            "A11Y_LINK_IN_TEXT_BLOCK",
        ),
        (
            "squirrelscan:accessibility/autocomplete-tokens",
            "A11Y_WCAG_IDENTIFY_INPUT_PURPOSE",
        ),
        ("seomator:a11y-touch-targets", "A11Y_TAP_TARGETS_SMALL"),
        (
            "squirrelscan:accessibility/touch-targets",
            "A11Y_WCAG_TARGET_SIZE_MINIMUM",
        ),
    ];
    for pair in expected {
        assert!(COVERAGE.contains(&pair), "missing {pair:?}");
    }
}
