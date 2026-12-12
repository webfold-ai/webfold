//! Findings from webfold's own WCAG rule engine (`crate::a11y`), read from `probes.layout[i].a11y`.
//!
//! The engine runs on the desktop layout of every page. Each of its 23 rules has one code here,
//! so the audit reports the whole engine. Where a markup concept of ours reports the same problem
//! on the page (see [`engine_check_for`]), the engine's findings fold into the markup finding, so
//! the incumbent's code fires and the defect is reported once.

use super::rules::Concept;
use crate::seo::SignalSeverity;
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};
use crate::seo_probe::layoutfacts::{A11yFact, LayoutFacts};
use crate::seo_rules::{finding, page_index};
use std::collections::HashSet;

/// Most findings of one code on one page. The last one says how many more were left out.
pub(super) const PER_RULE_CAP: usize = 20;

/// (engine rule id, our finding code), in the engine's catalog order.
pub(super) const ENGINE_CODES: &[(&str, &str)] = &[
    ("non-text-content", "A11Y_WCAG_NON_TEXT_CONTENT"),
    ("info-relationships", "A11Y_WCAG_INFO_RELATIONSHIPS"),
    ("identify-input-purpose", "A11Y_WCAG_IDENTIFY_INPUT_PURPOSE"),
    ("contrast-minimum", "A11Y_WCAG_CONTRAST_MINIMUM"),
    ("resize-text", "A11Y_WCAG_RESIZE_TEXT"),
    ("contrast-enhanced", "A11Y_WCAG_CONTRAST_ENHANCED"),
    ("reflow", "A11Y_WCAG_REFLOW"),
    ("non-text-contrast", "A11Y_WCAG_NON_TEXT_CONTRAST"),
    ("text-spacing", "A11Y_WCAG_TEXT_SPACING"),
    ("keyboard", "A11Y_WCAG_KEYBOARD"),
    ("no-keyboard-trap", "A11Y_WCAG_NO_KEYBOARD_TRAP"),
    ("bypass-blocks", "A11Y_WCAG_BYPASS_BLOCKS"),
    ("page-titled", "A11Y_WCAG_PAGE_TITLED"),
    ("focus-order", "A11Y_WCAG_FOCUS_ORDER"),
    ("link-purpose", "A11Y_WCAG_LINK_PURPOSE"),
    ("headings-labels", "A11Y_WCAG_HEADINGS_LABELS"),
    ("focus-visible", "A11Y_WCAG_FOCUS_VISIBLE"),
    ("label-in-name", "A11Y_WCAG_LABEL_IN_NAME"),
    ("target-size-minimum", "A11Y_WCAG_TARGET_SIZE_MINIMUM"),
    ("language-of-page", "A11Y_WCAG_LANGUAGE_OF_PAGE"),
    ("labels-instructions", "A11Y_WCAG_LABELS_INSTRUCTIONS"),
    ("duplicate-id", "A11Y_WCAG_DUPLICATE_ID"),
    ("name-role-value", "A11Y_WCAG_NAME_ROLE_VALUE"),
];

/// The layout facts of `page`, when they were collected and the engine ran on them.
pub(super) fn layout_for<'a>(
    inputs: &'a SiteInputs,
    page: &CrawledPage,
) -> Option<&'a LayoutFacts> {
    let i = page_index(inputs, page)?;
    let l = inputs.probes.layout.get(i)?;
    (l.error.is_none() && !l.a11y_rules_run.is_empty()).then_some(l)
}

/// The engine check that reports the same problem as one of our markup concepts, when there is one: the engine rule
/// id, and the wording that identifies the check inside that rule. Several engine rules are broad (1.3.1 covers
/// lists, tables and headings; 4.1.2 covers roles, names and ARIA attributes), so the rule id alone does not say two
/// findings are about one problem. An empty wording list means the rule has a single check.
///
/// The markup concept is always judged, so the incumbent's code fires with or without layout facts. When the engine
/// reports the same check on the page, those findings fold into the markup finding (see [`absorb`]), so the defect
/// is reported once. An engine finding of another check under the same rule is not folded. `MainLandmark` has no
/// engine check: the engine's bypass-blocks passes a page that has headings and no `main`.
pub(super) fn engine_check_for(c: Concept) -> Option<(&'static str, &'static [&'static str])> {
    use Concept::*;
    Some(match c {
        AxeImageAlt => ("non-text-content", &["Image has no alt attribute"]),
        InputImageAlt => ("non-text-content", &["Image button has no alt text"]),
        ObjectAlt => (
            "non-text-content",
            &["<object> has no text alternative or fallback content"],
        ),
        HeadingOrder => ("info-relationships", &["Heading level skipped"]),
        TableHeaders => (
            "info-relationships",
            &["Table looks like a data table but has no header cells"],
        ),
        TdHeaders => (
            "info-relationships",
            &["headers= references an id that does not exist"],
        ),
        Dlitem => ("info-relationships", &["is not contained in a <dl>"]),
        ListStructure => ("info-relationships", &["child that is not an <li>"]),
        ListitemParent => ("info-relationships", &["<li> is not contained in"]),
        AutocompleteToken => (
            "identify-input-purpose",
            &["autocomplete has an invalid value"],
        ),
        ZoomDisabled => ("resize-text", &[]),
        LinkEmpty => ("link-purpose", &["Link has no accessible name"]),
        LinkGeneric => ("link-purpose", &["Link text does not describe its purpose"]),
        IdenticalLinks => (
            "link-purpose",
            &["Same link text leads to a different destination"],
        ),
        EmptyHeading => ("headings-labels", &["Heading is empty"]),
        LabelNameMismatch => ("label-in-name", &[]),
        DuplicateIdAll => ("duplicate-id", &[]),
        ButtonName => (
            "name-role-value",
            &["Element with role \"button\" has no accessible name"],
        ),
        FrameTitle => ("name-role-value", &["Frame has no title"]),
        AriaRole => (
            "name-role-value",
            &["Invalid ARIA role", "Abstract ARIA role must not be used"],
        ),
        AriaHiddenFocus | AriaHiddenBody => (
            "name-role-value",
            &["element is, or contains, focusable content"],
        ),
        AriaValidAttr => ("name-role-value", &["Unknown ARIA attribute"]),
        AriaValidValue => ("name-role-value", &["ARIA attribute has an invalid value"]),
        AriaRequiredAttr => ("name-role-value", &["requires the "]),
        AriaRequiredParent => ("name-role-value", &["is not inside a required parent role"]),
        AriaIdRef => (
            "name-role-value",
            &["ARIA attribute references an id that does not exist"],
        ),
        _ => return None,
    })
}

/// Whether an engine finding (as built by `engine_finding`) is of the check `engine_check_for` names for `c`.
pub(super) fn same_check(c: Concept, engine_rule: &str, engine_message: &str) -> bool {
    match engine_check_for(c) {
        Some((rule, wording)) if rule == engine_rule => {
            wording.is_empty() || wording.iter().any(|w| engine_message.contains(w))
        }
        _ => false,
    }
}

/// Folds the engine's findings of one check into the markup finding for the same problem: the
/// engine's code goes into `also`, the severity is the higher of the two, the finding is scored
/// when either was, and the message says what the engine saw.
pub(super) fn absorb(into: &mut Finding, engine: Vec<Finding>) {
    let Some(first) = engine.first() else {
        return;
    };
    let more = match engine.len() {
        1 => String::new(),
        n => format!(" (and {} more from the engine)", n - 1),
    };
    into.message
        .push_str(&format!(" | Layout engine: {}{more}", first.message));
    for f in engine {
        if f.severity == SignalSeverity::Fail {
            into.severity = SignalSeverity::Fail;
        }
        into.penalized |= f.penalized;
        if !into.also.contains(&f.code) {
            into.also.push(f.code);
        }
    }
}

/// Keeps at most [`PER_RULE_CAP`] findings of one code on a page and says how many were left out
/// in the last one.
pub(super) fn capped(mut found: Vec<Finding>) -> Vec<Finding> {
    let total = found.len();
    if total <= PER_RULE_CAP {
        return found;
    }
    found.truncate(PER_RULE_CAP);
    if let Some(last) = found.last_mut() {
        last.message
            .push_str(&format!(" ({} more not listed)", total - PER_RULE_CAP));
    }
    found
}

/// Findings of the engine on one page, grouped by engine rule id. Confidence sets `penalized`; a
/// deterministic serious or critical finding is a Fail, everything else a Warn.
pub(super) fn findings_by_rule(
    l: &LayoutFacts,
    page: &CrawledPage,
) -> Vec<(&'static str, Vec<Finding>)> {
    let contrast_els: HashSet<usize> = l
        .a11y
        .iter()
        .filter(|f| f.rule == "contrast-minimum")
        .filter_map(|f| f.el_idx)
        .collect();
    let mut out = Vec::new();
    for &(rule, code) in ENGINE_CODES {
        // Target size is decided from the mobile boxes in `layout_facts::target_size`: the engine's
        // desktop boxes disagree with the rendered layout.
        if rule == "target-size-minimum" {
            continue;
        }
        let found: Vec<Finding> = l
            .a11y
            .iter()
            .filter(|f| f.rule == rule)
            .filter(|f| {
                // AAA contrast on an element that already fails AA is the same defect.
                rule != "contrast-enhanced" || !f.el_idx.is_some_and(|e| contrast_els.contains(&e))
            })
            .map(|f| engine_finding(f, code, page))
            .collect();
        if !found.is_empty() {
            out.push((rule, capped(found)));
        }
    }
    out
}

fn engine_finding(f: &A11yFact, code: &'static str, page: &CrawledPage) -> Finding {
    let penalized = f.confidence == "deterministic";
    let severity = if penalized && matches!(f.severity.as_str(), "serious" | "critical") {
        SignalSeverity::Fail
    } else {
        SignalSeverity::Warn
    };
    let message = format!(
        "WCAG {} Level {} ({}, {}): {} Selector: {}. Source: webfold's rule engine on its modelled style and desktop layout at 1280px.",
        f.sc, f.level, f.rule, f.confidence, f.message, f.selector
    );
    finding(
        "accessibility",
        code,
        severity,
        message,
        Some(&page.url),
        penalized,
    )
}
