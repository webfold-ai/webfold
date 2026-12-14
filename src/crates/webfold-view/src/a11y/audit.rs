//! The rule registry and the `audit_all` entry point.

use super::finding::{A11yFinding, AuditCx, Level, RuleInfo, RuleKind, ViewportParams};
use super::{rules_content as c, rules_interactive as i, rules_visual as v};
use crate::css::{StyleResolver, Stylesheet};
use crate::dom::Document;

macro_rules! rule {
    ($id:literal, $sc:literal, $level:ident, $kind:ident, $doc:literal, $f:path) => {
        RuleInfo {
            id: $id,
            sc: $sc,
            level: Level::$level,
            kind: RuleKind::$kind,
            doc: $doc,
            run: $f,
        }
    };
}

static CATALOG: &[RuleInfo] = &[
    rule!("non-text-content", "1.1.1", A, Mixed,
        "Missing alt/name on img, input[type=image], area, role=img, object, canvas is deterministic; alt quality (file names, length, decorative-with-name) is advisory.",
        c::non_text_content),
    rule!("info-relationships", "1.3.1", A, Mixed,
        "List/dl content model, dangling headers=/for=, invalid scope are deterministic; heading level skips, data tables without th, ungrouped radios, nameless fieldsets are advisory.",
        c::info_relationships),
    rule!("identify-input-purpose", "1.3.5", AA, Mixed,
        "Invalid autocomplete tokens are deterministic; missing autocomplete on fields that look like user data is advisory.",
        c::identify_input_purpose),
    rule!("contrast-minimum", "1.4.3", AA, Mixed,
        "Computed colour ratio (alpha/opacity composited) vs 4.5:1 or 3:1 large text; deterministic on solid backdrops, advisory with background images.",
        v::contrast_minimum),
    rule!("resize-text", "1.4.4", AA, Deterministic,
        "Viewport meta that disables zoom (user-scalable=no, maximum-scale<2).",
        v::resize_text),
    rule!("contrast-enhanced", "1.4.6", AAA, Mixed,
        "Same method as 1.4.3 with 7:1 / 4.5:1 thresholds.",
        v::contrast_enhanced),
    rule!("reflow", "1.4.10", AA, Mixed,
        "Explicit pixel widths wider than the reflow viewport are deterministic; geometry overflow in webfold's layout engine is advisory.",
        v::reflow),
    rule!("non-text-contrast", "1.4.11", AA, Mixed,
        "Form-field boundary vs backdrop 3:1 is deterministic; button boundaries are advisory.",
        v::non_text_contrast),
    rule!("text-spacing", "1.4.12", AA, Advisory,
        "Clipped text in fixed-height boxes (F104 pattern); needs rendering with user spacing to confirm.",
        v::text_spacing),
    rule!("keyboard", "2.1.1", A, Mixed,
        "Interactive ARIA role without tabindex is deterministic; mouse-only inline handlers on non-focusable elements are advisory.",
        i::keyboard),
    rule!("no-keyboard-trap", "2.1.2", A, Advisory,
        "Static tab order that never leaves a dialog region; scripted escape is invisible to the check.",
        i::no_keyboard_trap),
    rule!("bypass-blocks", "2.4.1", A, Mixed,
        "Skip link to a missing id is deterministic; absence of skip link, main landmark and headings is advisory.",
        i::bypass_blocks),
    rule!("page-titled", "2.4.2", A, Mixed,
        "Missing or empty <title> is deterministic; generic titles are advisory.",
        c::page_titled),
    rule!("focus-order", "2.4.3", A, Advisory,
        "Positive tabindex values.",
        i::focus_order),
    rule!("link-purpose", "2.4.4", A, Mixed,
        "Links without an accessible name are deterministic; generic text and same-text/different-target are advisory.",
        c::link_purpose),
    rule!("headings-labels", "2.4.6", AA, Deterministic,
        "Empty headings and empty <label> elements.",
        c::headings_labels),
    rule!("focus-visible", "2.4.7", AA, Mixed,
        "Computed style under forced :focus/:focus-visible vs default must differ visibly; advisory when unparsed :focus selectors exist.",
        v::focus_visible),
    rule!("label-in-name", "2.5.3", A, Deterministic,
        "Visible label text must be contained in an aria-label/aria-labelledby name.",
        c::label_in_name),
    rule!("target-size-minimum", "2.5.8", AA, Mixed,
        "24x24px targets with spacing exception modelled; inline-link exception advisory; essential/equivalent exceptions not modelled.",
        v::target_size),
    rule!("language-of-page", "3.1.1", A, Deterministic,
        "html[lang] present and syntactically valid BCP 47.",
        c::language_of_page),
    rule!("labels-instructions", "3.3.2", A, Advisory,
        "Controls named only by aria-label/title/placeholder lack a visible label.",
        c::labels_instructions),
    rule!("duplicate-id", "4.1.1", A, Deterministic,
        "Duplicate id values (SC obsolete in WCAG 2.2).",
        c::duplicate_id),
    rule!("name-role-value", "4.1.2", A, Mixed,
        "Role validity, required names, required ARIA attributes/context, ARIA attribute names/values, id references, aria-hidden focusables are deterministic; nested interactive controls advisory.",
        i::name_role_value),
];

/// Every rule, with the success criterion it implements and whether it is deterministic,
/// advisory or mixed (each finding carries its own confidence).
pub fn rule_catalog() -> &'static [RuleInfo] {
    CATALOG
}

fn run(
    doc: &Document,
    sheet: &Stylesheet,
    viewport: ViewportParams,
    only: Option<&[&str]>,
) -> Vec<A11yFinding> {
    let styles = StyleResolver::new(doc, sheet);
    let cx = AuditCx::new(doc, sheet, viewport, &styles);
    let mut out = Vec::new();
    for rule in CATALOG {
        if only.is_some_and(|ids| !ids.contains(&rule.id)) {
            continue;
        }
        out.extend((rule.run)(&cx));
    }
    out.sort_by(|a, b| {
        (a.sc, a.rule, a.el_idx, &a.message).cmp(&(b.sc, b.rule, b.el_idx, &b.message))
    });
    out
}

/// Run every rule in [`rule_catalog`] and return all findings, ordered by success criterion,
/// rule, document position and message (stable across runs).
pub fn audit_all(doc: &Document, sheet: &Stylesheet, viewport: ViewportParams) -> Vec<A11yFinding> {
    run(doc, sheet, viewport, None)
}

/// Run only the listed rule ids (see [`rule_catalog`]).
pub fn audit_rules(
    doc: &Document,
    sheet: &Stylesheet,
    viewport: ViewportParams,
    rule_ids: &[&str],
) -> Vec<A11yFinding> {
    run(doc, sheet, viewport, Some(rule_ids))
}
