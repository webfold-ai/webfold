//! Findings from webfold's own WCAG rule engine (`crate::a11y`), read from `probes.layout[i].a11y`.
//!
//! The engine runs on the desktop layout of every page. Each of its 23 rules has one code here,
//! so the audit reports the whole engine. A markup concept of ours that the engine checks as well
//! is skipped in `page_checks` when the layout fact is present (see [`covers`]), so one defect is
//! reported once.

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

/// Whether the engine checks the same problem as one of our markup concepts. Those concepts are
/// skipped when the engine ran, so the page is not reported twice.
pub(super) fn covers(c: Concept) -> bool {
    use Concept::*;
    matches!(
        c,
        AxeImageAlt
            | InputImageAlt
            | ObjectAlt
            | HeadingOrder
            | TableHeaders
            | TdHeaders
            | ThDataCells
            | DefinitionList
            | Dlitem
            | ListStructure
            | ListitemParent
            | AutocompleteToken
            | ZoomDisabled
            | MainLandmark
            | LinkEmpty
            | LinkGeneric
            | IdenticalLinks
            | EmptyHeading
            | LabelNameMismatch
            | DuplicateIdAll
            | AriaValidAttr
            | AriaValidValue
            | AriaRequiredAttr
            | AriaRequiredParent
            | AriaRequiredChildren
            | AriaIdRef
    )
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

/// Findings of the engine on one page. Confidence sets `penalized`; a deterministic serious or
/// critical finding is a Fail, everything else a Warn.
pub(super) fn findings(l: &LayoutFacts, page: &CrawledPage) -> Vec<Finding> {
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
        out.extend(capped(found));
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
