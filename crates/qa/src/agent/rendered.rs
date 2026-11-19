//! Rendered-page accessibility audit — wires webfold's computed-render a11y primitives and
//! glossa's locale cross-reference into `agent::invariant`'s existing `AuditReport`/
//! `InvariantViolation` shape.
//!
//! [`invariant::audit_html`] operates on raw markup text via regex: enough to know whether an
//! `<img>` tag literally has an `alt=` attribute, nothing that needs a rendered page. This
//! module is the "rendered" half — it parses `html` into a `webfold::dom::Document`, runs
//! webfold's CSS cascade + box-model layout engine, and layers WCAG-shaped checks on top of the
//! resulting computed styles, geometry, and DOM structure. It reuses [`AuditReport`]/
//! [`InvariantViolation`] rather than inventing a parallel report type; [`audit_rendered`] is
//! the single composed entry point that runs the existing string checks plus everything here.
//!
//! ## Deterministic vs. heuristic — read this before trusting a violation blindly
//!
//! This is the whole point of this module (see the research it's based on: WCAG automation is
//! only trustworthy when it's honest about what's a measured fact vs. an advisory signal):
//!
//! - **Deterministic, given webfold's documented coverage gaps**: computed contrast ratios
//!   ([`audit_contrast`]), invalid/abstract ARIA `role` attributes
//!   ([`audit_aria`]), and — when glossa data is supplied — the dominant-locale mismatch check
//!   in [`audit_language`]. These are computed facts about the parsed DOM/CSS/locale data, not
//!   guesses; their imprecision comes only from the documented gaps in the underlying primitive
//!   (webfold's CSS cascade has no `!important`/pseudo-class support, `accessible_name` doesn't
//!   implement the accname spec's fieldset/legend or embedded-control recursion, etc.).
//! - **Deterministic geometry, non-deterministic applicability**: [`audit_target_size`] and
//!   [`audit_focus_obscured`] measure real post-layout rectangles (webfold's
//!   `layout_page_with_geometry`), but WCAG's own success criteria carve out exceptions (inline
//!   text links, "essential" targets, z-index/paint-order occlusion) that a static measurement
//!   cannot evaluate — surfaced at `Warning` severity, described as candidates, not confirmed
//!   failures.
//! - **Pure heuristic**: [`audit_keyboard_focus`]'s tab-trap signal. webfold's CDP layer has no
//!   live JS execution — `Input.dispatchKeyEvent` is a documented no-op and
//!   `Page.captureScreenshot` returns "unsupported" — so this is a static DOM-order traversal,
//!   not a live focus simulation. It can prove a trap that's structurally inescapable (nothing
//!   outside a dialog region anywhere in the tab order), but it cannot observe a `keydown`
//!   handler re-focusing an element, and it makes **no** claim about SC 2.4.7 Focus Visible —
//!   that needs before/after screenshot diffing, which does not exist anywhere in this stack
//!   yet. Every violation this produces says so explicitly in its `description`.
//! - **Text-matching, not DOM-matching**: [`audit_language`]'s SC 3.1.2 "parts" check. Glossa
//!   only tracks a fragment's *source* location (file/line/column in the original component
//!   source) — there is no DOM selector or XPath in a [`glossa::LocaleRegion`]. The only bridge
//!   this module can offer today is the fragment's `rendered_text` reported back to the caller
//!   for them to locate in the audited HTML (see that function's doc comment) — it does not
//!   pretend to resolve a precise DOM node.

use std::time::Instant;

use glossa::{dominant_locale, parts_needing_lang_attr, LocaleRegion};
use webfold::a11y::{
    accessible_name, describe_selector, drive_tab_traversal, effective_colors, effective_role,
    element_rect, focusable_elements, rects_overlap, validate_all_roles, TabDirection,
};
use webfold::css::{cascade_declarations, collect_stylesheet, Stylesheet};
use webfold::dom::{ChildRef, Document};
use webfold::headless::build_dom_tree;
use webfold::layout::{layout_page_with_geometry, resolve_style, ElementRect};

use crate::agent::invariant::{
    audit_html, contrast_ratio, AuditReport, InvariantViolation, ViolationSeverity,
};

/// WAI-ARIA roles whose accessible name the accname algorithm requires to be non-empty for the
/// element to be usable by assistive technology (WCAG SC 4.1.2 Name, Role, Value). Not the full
/// WAI-ARIA "requires accessible name" table — the common interactive widget roles relevant to a
/// keyboard/name-role-value audit, matching the same scope [`webfold::a11y::effective_role`]'s
/// implicit-role table documents itself as covering.
const NAME_REQUIRED_ROLES: &[&str] = &[
    "button",
    "link",
    "textbox",
    "checkbox",
    "radio",
    "switch",
    "slider",
    "combobox",
    "searchbox",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "option",
    "tab",
    "treeitem",
    "spinbutton",
];

/// The minimum WCAG SC 2.5.8 Target Size (Minimum) side length, in CSS pixels.
const MIN_TARGET_SIZE_PX: i64 = 24;

/// Glossa locale data a caller supplies to [`audit_language`]/[`audit_rendered`] for the
/// strengthened SC 3.1.1/3.1.2 language checks. Optional: without it, [`audit_language`]
/// contributes no violations (the plain "does `<html lang>` exist at all" check remains covered
/// by [`audit_html`]'s existing regex-based rule).
///
/// `regions` is typically the output of `glossa::locale_map(catalog, lock, target_locale,
/// source_locale)`; `declared_page_lang` is the `lang` value the rendered page is expected (or
/// known) to declare — pass the value read from the audited HTML's `<html lang="...">`, or
/// whatever the build's target locale was, depending on what the caller wants cross-checked.
#[derive(Debug, Clone, Copy)]
pub struct GlossaContext<'a> {
    pub regions: &'a [LocaleRegion],
    pub declared_page_lang: &'a str,
}

/// Parse `html` into a webfold DOM [`Document`] using webfold's own canonical HTML entry point
/// (`webfold::headless::build_dom_tree`) — the same parser webfold's own `layout`/`css`/`a11y`
/// tests build their `Document`s with. Never write a second HTML parser here. `base_uri` is a
/// fixed placeholder: webfold-qa audits markup, not a live fetched page, so there is no real
/// origin to resolve relative URLs against.
pub fn parse_html(html: &str) -> Document {
    build_dom_tree(html, "https://webfold-qa.audit/")
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max).collect();
        out.push('…');
        out
    }
}

/// Text directly owned by `el_idx` — its own immediate text-node children only, not text
/// belonging to nested descendant elements. Used to decide which elements are the actual text
/// leaves worth a contrast check, rather than re-checking every block-level ancestor that also
/// happens to get a rect (see [`webfold::layout::ElementRect`]'s coverage rules: every
/// `Display::Block` element gets a rect regardless of whether it has its own text). Returns
/// `None` if `el_idx` has no direct text or it's all whitespace.
fn own_direct_text(doc: &Document, el_idx: usize) -> Option<String> {
    let el = doc.elements.get(el_idx)?;
    let mut text = String::new();
    for child in &el.node.children {
        if let ChildRef::Text(t) = child {
            if let Some(node) = doc.nodes.get(*t) {
                text.push_str(&node.node_value);
            }
        }
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// The resolved `position` value for `el_idx`, read directly off the cascade + inline style
/// rather than through `webfold::layout::BoxStyle` — `BoxStyle` only models `position: relative`
/// (`relative: bool`; see `layout::apply_declaration`'s `"position"` arm), so `fixed`/`sticky`
/// are parsed and silently dropped by webfold's layout engine. SC 2.4.11 Focus Not Obscured
/// needs exactly the values `BoxStyle` throws away, so this mirrors
/// `layout::resolve_style`'s own precedence by hand: stylesheet cascade first (last declaration
/// wins per property, matching `cascade_declarations`' documented ordering), then this element's
/// own inline `style="..."` overriding it unconditionally (CSS2 §6.4.1 — inline always wins
/// regardless of specificity).
fn resolved_position(doc: &Document, sheet: &Stylesheet, el_idx: usize) -> Option<String> {
    let mut position = None;
    for (prop, val) in cascade_declarations(doc, el_idx, sheet) {
        if prop.eq_ignore_ascii_case("position") {
            position = Some(val.to_ascii_lowercase());
        }
    }
    if let Some(style_attr) = doc.elements.get(el_idx).and_then(|e| e.attr("style")) {
        for decl in style_attr.split(';') {
            if let Some((prop, val)) = decl.split_once(':') {
                if prop.trim().eq_ignore_ascii_case("position") {
                    position = Some(val.trim().to_ascii_lowercase());
                }
            }
        }
    }
    position
}

/// SC 1.4.3 Contrast (Minimum) / SC 1.4.11 Non-text Contrast, computed from webfold's actual CSS
/// cascade rather than regexed inline styles: for every rendered element that directly owns
/// non-whitespace text (see [`own_direct_text`]), resolves its effective foreground/background
/// via `webfold::a11y::effective_colors` (which walks the ancestor chain for whichever of
/// `color`/`background` the element didn't set itself) and feeds both into webfold-qa's own
/// `contrast_ratio` — one formula, used everywhere in this crate, not two silently-diverging
/// copies.
///
/// **Large-text classification (3:1 vs 4.5:1)**: `webfold::layout::BoxStyle` doesn't inherit
/// `font-size` down the tree (only an element's own declared/cascaded value, per
/// `resolve_style`) and has no font-weight field at all, so this can only ever detect "large
/// text" when an element directly declares `font-size >= 24px` on itself — the 14pt/bold
/// exception is never applied, because there's no signal to apply it from. Every violation
/// description says explicitly which threshold was used and why, per the task's conservative-
/// default instruction: anything not provably >=24px is scored against the stricter 4.5:1
/// threshold.
pub fn audit_contrast(
    doc: &Document,
    sheet: &Stylesheet,
    rects: &[ElementRect],
) -> Vec<InvariantViolation> {
    let mut violations = Vec::new();
    for rect in rects {
        let Some(text) = own_direct_text(doc, rect.el_idx) else {
            continue;
        };
        let style = resolve_style(doc, rect.el_idx, sheet);
        let (fg, bg) = effective_colors(doc, sheet, rect.el_idx);
        let ratio = contrast_ratio((fg.0, fg.1, fg.2), (bg.0, bg.1, bg.2));
        let large = style.font_size_px.map(|px| px >= 24).unwrap_or(false);
        let threshold = if large { 3.0 } else { 4.5 };
        if ratio < threshold {
            let size_note = match style.font_size_px {
                Some(px) if large => format!(
                    "classified large-text by font-size alone (declared {px}px >= 24px); webfold does not track font-weight, so the 14pt-bold exception is never applied"
                ),
                Some(px) => format!("declared font-size {px}px did not reach the 24px large-text cutoff; scored at the normal-text threshold"),
                None => "no font-size could be resolved on this element (webfold's cascade doesn't inherit font-size); defaulted to the conservative normal-text threshold".to_string(),
            };
            violations.push(InvariantViolation {
                rule: if large { "WCAG-1.4.3-LARGE".into() } else { "WCAG-1.4.3".into() },
                severity: ViolationSeverity::Critical,
                description: format!(
                    "Computed contrast ratio {:.2}:1 for \"{}\" is below the {:.1}:1 threshold — fg rgb({},{},{}) on bg rgb({},{},{}). {}.",
                    ratio,
                    truncate(&text, 40),
                    threshold,
                    fg.0, fg.1, fg.2, bg.0, bg.1, bg.2,
                    size_note,
                ),
                snippet: None,
                selector: Some(describe_selector(doc, rect.el_idx)),
            });
        }
    }
    violations
}

/// SC 2.5.8 Target Size (Minimum): every Tab-focusable element's rendered rect (real post-layout
/// geometry from `layout_page_with_geometry`, not markup order) must be at least 24x24 CSS px.
/// Reported at `Warning` severity, not `Critical`: the measurement itself is exact, but SC 2.5.8
/// has real exceptions (inline text links, "essential" controls, an equivalent same-purpose
/// target elsewhere on the page at full size) that no static analysis can evaluate — treat each
/// result as a candidate needing a quick manual look, not a confirmed failure.
pub fn audit_target_size(doc: &Document, rects: &[ElementRect]) -> Vec<InvariantViolation> {
    let mut violations = Vec::new();
    for idx in focusable_elements(doc) {
        if let Some(rect) = element_rect(rects, idx) {
            if rect.w < MIN_TARGET_SIZE_PX || rect.h < MIN_TARGET_SIZE_PX {
                violations.push(InvariantViolation {
                    rule: "WCAG-2.5.8".into(),
                    severity: ViolationSeverity::Warning,
                    description: format!(
                        "Focusable target measures {}x{}px, below the 24x24 CSS px SC 2.5.8 minimum. Geometry is measured exactly; the spec's inline-text/essential/equivalent-target exceptions are not evaluated — confirm manually before treating this as a confirmed failure.",
                        rect.w, rect.h
                    ),
                    snippet: None,
                    selector: Some(describe_selector(doc, idx)),
                });
            }
        }
    }
    violations
}

/// SC 2.4.11 Focus Not Obscured (Minimum): flags a focusable element whose rendered rect
/// overlaps a `position: fixed`/`sticky` element's rect (a sticky header/footer/cookie-banner
/// being the classic real-world case). `Warning` severity: an axis-aligned rect overlap is a
/// measured geometric fact, but this engine has no z-index/paint-order/opacity model, so overlap
/// doesn't prove the fixed element visually sits *on top of* (rather than behind) the focusable
/// one — confirm with a live render before treating this as confirmed occlusion.
pub fn audit_focus_obscured(
    doc: &Document,
    sheet: &Stylesheet,
    rects: &[ElementRect],
) -> Vec<InvariantViolation> {
    let mut violations = Vec::new();
    let fixed_rects: Vec<(&ElementRect, String)> = rects
        .iter()
        .filter_map(|r| {
            let pos = resolved_position(doc, sheet, r.el_idx)?;
            if pos == "fixed" || pos == "sticky" {
                Some((r, pos))
            } else {
                None
            }
        })
        .collect();
    if fixed_rects.is_empty() {
        return violations;
    }
    for idx in focusable_elements(doc) {
        let Some(target_rect) = element_rect(rects, idx) else {
            continue;
        };
        for (fixed_rect, pos) in &fixed_rects {
            if fixed_rect.el_idx == idx {
                continue;
            }
            if rects_overlap(target_rect, fixed_rect) {
                violations.push(InvariantViolation {
                    rule: "WCAG-2.4.11".into(),
                    severity: ViolationSeverity::Warning,
                    description: format!(
                        "Focusable element's rect overlaps a position:{pos} element's rect ({}) — possible SC 2.4.11 Focus Not Obscured failure. This is a measured rect overlap, not confirmed visual occlusion: no z-index/opacity/paint-order model exists here — confirm manually or with a live render.",
                        describe_selector(doc, fixed_rect.el_idx)
                    ),
                    snippet: None,
                    selector: Some(describe_selector(doc, idx)),
                });
            }
        }
    }
    violations
}

/// SC 2.1.1 Keyboard / SC 2.1.2 No Keyboard Trap / SC 2.4.3 Focus Order — a **heuristic**
/// pass over `webfold::a11y::drive_tab_traversal`'s static DOM-order Tab simulation. Runs enough
/// steps to see the order wrap at least twice (`2 * focusable count`, minimum 2), and surfaces a
/// `Warning` violation only when `TabTrace::possible_trap` is set — i.e. every simulated stop
/// stayed inside the same `role="dialog"`/`<dialog>` ancestor the trace started in, meaning
/// there is structurally nowhere else in the tab order to escape to.
///
/// This can prove that specific, fully-static trap shape. It proves nothing else: webfold's CDP
/// layer executes no JavaScript (`Input.dispatchKeyEvent` is a documented no-op,
/// `Page.captureScreenshot` returns "unsupported"), so a `keydown`-handler-based trap is
/// invisible to it, and SC 2.4.7 Focus Visible (which needs a real before/after screenshot diff
/// per focus stop) is not attempted here at all — that capability doesn't exist anywhere in this
/// stack yet. Every violation this function emits states that plainly.
pub fn audit_keyboard_focus(doc: &Document, rects: &[ElementRect]) -> Vec<InvariantViolation> {
    let mut violations = Vec::new();
    let order = focusable_elements(doc);
    if order.is_empty() {
        return violations;
    }
    let steps = (order.len() * 2).max(2);
    let trace = drive_tab_traversal(doc, rects, steps, TabDirection::Forward);
    if trace.possible_trap {
        violations.push(InvariantViolation {
            rule: "WCAG-2.1.2".into(),
            severity: ViolationSeverity::Warning,
            description: format!(
                "HEURISTIC (static DOM-order Tab traversal, no live JS execution): {}. This is evidence toward SC 2.1.1/2.1.2/2.4.3, not proof of a runtime trap — webfold's CDP dispatchKeyEvent/captureScreenshot are no-op stubs, so a keydown-handler-based trap or escape can't be observed, and SC 2.4.7 Focus Visible is not checked at all (that needs live screenshot diffing, which does not exist here). Confirm with manual or live-browser testing before treating this as a confirmed defect.",
                trace
                    .trap_reason
                    .clone()
                    .unwrap_or_else(|| "focus never left its starting dialog region across the simulated Tab order".to_string())
            ),
            snippet: None,
            selector: None,
        });
    }
    violations
}

/// SC 4.1.2 Name, Role, Value — a DOM-grounded, strictly more capable replacement for
/// `audit_html`'s regex-based button/label checks (rule ids kept distinct — see this module's
/// doc comment — specifically so the two check families are never confused with each other in a
/// report). Two deterministic facts, given `webfold::a11y`'s documented coverage:
///
/// 1. Every `role="..."` attribute in the document is validated against the WAI-ARIA 1.2
///    taxonomy (`validate_all_roles`) — an unrecognized token is `Critical`; a real-but-abstract
///    role (the spec forbids using these directly) is `Critical` too, with a distinct reason.
/// 2. Every focusable element whose effective role is in [`NAME_REQUIRED_ROLES`] must have a
///    non-empty accessible name (`accessible_name`, the W3C accname priority chain:
///    `aria-labelledby` > `aria-label` > native labeling > `title`) — an empty result is
///    `Critical`. `accessible_name`'s own documented gaps (fieldset/legend, table/caption, the
///    full embedded-control recursion) apply here unchanged; this can under-detect a name in
///    those specific cases, never over-detect one.
pub fn audit_aria(doc: &Document) -> Vec<InvariantViolation> {
    let mut violations = Vec::new();
    for rc in validate_all_roles(doc) {
        if !rc.valid {
            let reason = if rc.used_abstract {
                "is a real WAI-ARIA role but abstract — the spec forbids using it directly in markup"
            } else {
                "is not a recognized WAI-ARIA 1.2 role"
            };
            violations.push(InvariantViolation {
                rule: "WCAG-4.1.2-ARIA-ROLE".into(),
                severity: ViolationSeverity::Critical,
                description: format!("role=\"{}\" {reason}", rc.raw),
                snippet: None,
                selector: Some(describe_selector(doc, rc.el_idx)),
            });
        }
    }
    for idx in focusable_elements(doc) {
        let role = effective_role(doc, idx);
        if NAME_REQUIRED_ROLES.contains(&role.as_str()) {
            let name = accessible_name(doc, idx);
            if name.trim().is_empty() {
                violations.push(InvariantViolation {
                    rule: "WCAG-4.1.2-ACC-NAME".into(),
                    severity: ViolationSeverity::Critical,
                    description: format!(
                        "Focusable element with role \"{role}\" has no computed accessible name (checked aria-labelledby, aria-label, native labeling, title — see webfold::a11y::accessible_name's documented gaps around fieldset/legend, table/caption, and embedded-control recursion)."
                    ),
                    snippet: None,
                    selector: Some(describe_selector(doc, idx)),
                });
            }
        }
    }
    violations
}

/// SC 3.1.1 Language of Page (strengthened) / SC 3.1.2 Language of Parts (new), driven entirely
/// by glossa's locale data — contributes nothing when `glossa` is `None` (the plain "does
/// `<html lang>` exist" check remains `audit_html`'s regex-based rule, unchanged and not
/// duplicated here).
///
/// - **SC 3.1.1** (`Critical`, deterministic given the supplied data): compares
///   `glossa::dominant_locale(ctx.regions)` — the locale most of the page's content fragments
///   actually render as, source-fallback fragments included — against `ctx.declared_page_lang`.
///   A mismatch means the declared `lang` doesn't reflect what's actually on the page, which is
///   the real SC 3.1.1 failure mode low translation coverage produces (declaring the *target*
///   locale while most content is still untranslated source-locale fallback).
/// - **SC 3.1.2** (`Warning`, text-matching not DOM-matching): every region
///   `glossa::parts_needing_lang_attr` returns is a content fragment whose locale differs from
///   `ctx.declared_page_lang`. Glossa only tracks *source* position (file/line/column in the
///   original component source, see [`glossa::LocaleRegion::locations`]) — there is no DOM
///   selector to hand back. Each violation instead reports the fragment's `rendered_text` for
///   the caller (or a human) to locate via literal text search in the audited HTML, exactly as
///   documented in `glossa::engine::locale_map`'s module docs — imprecise for short/repeated
///   strings, reliable for longer sentences. This function does not pretend otherwise.
pub fn audit_language(glossa: Option<&GlossaContext<'_>>) -> Vec<InvariantViolation> {
    let mut violations = Vec::new();
    let Some(ctx) = glossa else {
        return violations;
    };

    if let Some(dominant) = dominant_locale(ctx.regions) {
        if !ctx.declared_page_lang.eq_ignore_ascii_case(dominant) {
            violations.push(InvariantViolation {
                rule: "WCAG-3.1.1-MISMATCH".into(),
                severity: ViolationSeverity::Critical,
                description: format!(
                    "Declared page lang \"{}\" does not match glossa's computed dominant rendered-content locale \"{}\" (across {} fragments from glossa::locale_map, Translated + Fallback both counted, ties broken lexicographically). Deterministic given the supplied locale data — only as accurate as the locale_map/lockfile it was built from.",
                    ctx.declared_page_lang, dominant, ctx.regions.len()
                ),
                snippet: None,
                selector: Some("html".into()),
            });
        }
    }

    for region in parts_needing_lang_attr(ctx.regions, ctx.declared_page_lang) {
        let text_preview = truncate(region.rendered_text.trim(), 60);
        violations.push(InvariantViolation {
            rule: "WCAG-3.1.2".into(),
            severity: ViolationSeverity::Warning,
            description: format!(
                "Content locale \"{}\" (glossa status {:?}) differs from declared page lang \"{}\" and has no confirmed lang=\"{}\" attribute of its own. Glossa tracks only a source-code location, not a DOM selector — locate this by literal text search in the audited HTML (imprecise for short/repeated strings): \"{}\"",
                region.locale, region.status, ctx.declared_page_lang, region.locale, text_preview
            ),
            snippet: None,
            selector: None,
        });
    }
    violations
}

/// The composed rendered-page audit: runs every string-based check in [`audit_html`] plus every
/// rendered check in this module ([`audit_contrast`], [`audit_target_size`],
/// [`audit_focus_obscured`], [`audit_keyboard_focus`], [`audit_aria`], [`audit_language`]) and
/// folds all of it into one [`AuditReport`]. Does not touch or change [`audit_html`]'s own
/// signature or behavior — it calls it as-is and appends to what it returns.
///
/// `viewport_w`/`viewport_h` feed `webfold::layout::layout_page_with_geometry`'s box-model pass
/// (CSS px). `glossa` is optional — see [`GlossaContext`] and [`audit_language`] for what's
/// skipped without it.
///
/// See this module's doc comment for exactly which of the resulting violations are deterministic
/// facts and which are heuristics requiring manual/live confirmation — that distinction is
/// carried per-violation in each `description`, not just documented here.
pub fn audit_rendered(
    html: &str,
    viewport_w: i64,
    viewport_h: i64,
    glossa: Option<GlossaContext<'_>>,
) -> AuditReport {
    let start = Instant::now();
    let mut report = audit_html(html);

    let doc = parse_html(html);
    let sheet = collect_stylesheet(&doc);
    let (_, rects) = layout_page_with_geometry(&doc, viewport_w, viewport_h);

    let mut checks: Vec<Vec<InvariantViolation>> = vec![
        audit_contrast(&doc, &sheet, &rects),
        audit_target_size(&doc, &rects),
        audit_focus_obscured(&doc, &sheet, &rects),
        audit_keyboard_focus(&doc, &rects),
        audit_aria(&doc),
    ];
    // Only count the language check as a check that ran when there's actually glossa data to
    // check against — without it, `audit_language` contributes nothing and claiming a check
    // "passed" with zero inputs would be misleading.
    if glossa.is_some() {
        checks.push(audit_language(glossa.as_ref()));
    }

    for violations in checks {
        report.total_checks += 1;
        if violations.is_empty() {
            report.passed_checks += 1;
        }
        report.violations.extend(violations);
    }

    report.score = if report.total_checks > 0 {
        (report.passed_checks as f32 / report.total_checks as f32) * 100.0
    } else {
        100.0
    };
    report.duration_micros = start.elapsed().as_micros() as u64;
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use glossa::{ApeironTerm, LocaleStatus};

    fn make_region(text: &str, locale: &str, status: LocaleStatus) -> LocaleRegion {
        let terms = vec![ApeironTerm::Text(text.to_string())];
        let coord = ApeironTerm::compute_coord(&terms);
        LocaleRegion {
            coord,
            locations: vec![],
            key: None,
            locale: locale.to_string(),
            status,
            rendered_text: text.to_string(),
        }
    }

    #[test]
    fn parse_html_builds_a_document() {
        let doc = parse_html("<html><body><p>hi</p></body></html>");
        assert!(doc.document_element.is_some());
    }

    #[test]
    fn contrast_flags_white_on_white_and_passes_black_on_white() {
        let doc = parse_html(
            r#"<html><body><p style="color:#fff;background:#fff;">Invisible</p><p style="color:#000;background:#fff;">Fine</p></body></html>"#,
        );
        let sheet = collect_stylesheet(&doc);
        let (_, rects) = layout_page_with_geometry(&doc, 800, 600);
        let violations = audit_contrast(&doc, &sheet, &rects);
        assert_eq!(
            violations.len(),
            1,
            "only the white-on-white paragraph should fail: {violations:?}"
        );
        assert_eq!(violations[0].rule, "WCAG-1.4.3");
        assert_eq!(violations[0].severity, ViolationSeverity::Critical);
    }

    #[test]
    fn target_size_flags_small_focusable_rect() {
        let doc = parse_html(
            r#"<html><body><button id="go" style="width:10px;height:10px">Go</button></body></html>"#,
        );
        let (_, rects) = layout_page_with_geometry(&doc, 800, 600);
        let violations = audit_target_size(&doc, &rects);
        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].rule, "WCAG-2.5.8");
        assert_eq!(violations[0].severity, ViolationSeverity::Warning);
    }

    #[test]
    fn target_size_passes_a_big_enough_button() {
        let doc = parse_html(
            r#"<html><body><button id="go" style="width:80px;height:40px">Go</button></body></html>"#,
        );
        let (_, rects) = layout_page_with_geometry(&doc, 800, 600);
        let violations = audit_target_size(&doc, &rects);
        assert!(violations.is_empty(), "{violations:?}");
    }

    #[test]
    fn focus_obscured_flags_a_focusable_child_of_a_fixed_ancestor() {
        let doc = parse_html(
            r#"<html><body><header id="hdr" style="position:fixed;width:200px;height:50px;"><button id="skip">Skip</button></header></body></html>"#,
        );
        let sheet = collect_stylesheet(&doc);
        let (_, rects) = layout_page_with_geometry(&doc, 800, 600);
        let violations = audit_focus_obscured(&doc, &sheet, &rects);
        assert!(
            !violations.is_empty(),
            "button nested in a fixed header should overlap it"
        );
        assert_eq!(violations[0].rule, "WCAG-2.4.11");
    }

    #[test]
    fn focus_obscured_is_silent_with_no_fixed_elements() {
        let doc = parse_html(r#"<html><body><button id="go">Go</button></body></html>"#);
        let sheet = collect_stylesheet(&doc);
        let (_, rects) = layout_page_with_geometry(&doc, 800, 600);
        let violations = audit_focus_obscured(&doc, &sheet, &rects);
        assert!(violations.is_empty());
    }

    #[test]
    fn keyboard_focus_flags_a_real_static_trap() {
        let doc = parse_html(
            r#"<html><body><div role="dialog"><button id="a">A</button><button id="b">B</button></div></body></html>"#,
        );
        let (_, rects) = layout_page_with_geometry(&doc, 800, 600);
        let violations = audit_keyboard_focus(&doc, &rects);
        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].rule, "WCAG-2.1.2");
        assert!(violations[0].description.contains("HEURISTIC"));
    }

    #[test]
    fn keyboard_focus_silent_when_a_real_exit_exists() {
        let doc = parse_html(
            r#"<html><body><div role="dialog"><button id="a">A</button></div><button id="exit">Out</button></body></html>"#,
        );
        let (_, rects) = layout_page_with_geometry(&doc, 800, 600);
        let violations = audit_keyboard_focus(&doc, &rects);
        assert!(violations.is_empty());
    }

    #[test]
    fn aria_flags_invalid_and_abstract_roles() {
        let doc = parse_html(
            r#"<html><body><div role="not-a-role">x</div><div role="widget">y</div></body></html>"#,
        );
        let violations = audit_aria(&doc);
        assert_eq!(violations.len(), 2);
        assert!(violations.iter().all(|v| v.rule == "WCAG-4.1.2-ARIA-ROLE"));
    }

    #[test]
    fn aria_flags_missing_accessible_name_on_a_button() {
        let doc = parse_html(r#"<html><body><button id="mystery"></button></body></html>"#);
        let violations = audit_aria(&doc);
        assert!(violations.iter().any(|v| v.rule == "WCAG-4.1.2-ACC-NAME"));
    }

    #[test]
    fn aria_passes_a_properly_labeled_button() {
        let doc = parse_html(r#"<html><body><button id="ok">Submit</button></body></html>"#);
        let violations = audit_aria(&doc);
        assert!(violations.is_empty(), "{violations:?}");
    }

    #[test]
    fn language_none_context_contributes_nothing() {
        assert!(audit_language(None).is_empty());
    }

    #[test]
    fn language_flags_dominant_locale_mismatch() {
        let regions = vec![
            make_region("Bonjour", "fr", LocaleStatus::Translated),
            make_region("Au revoir", "fr", LocaleStatus::Translated),
        ];
        let ctx = GlossaContext {
            regions: &regions,
            declared_page_lang: "en",
        };
        let violations = audit_language(Some(&ctx));
        assert!(violations.iter().any(|v| v.rule == "WCAG-3.1.1-MISMATCH"));
    }

    #[test]
    fn language_flags_parts_needing_their_own_lang_attr() {
        let regions = vec![
            make_region("Hello", "en", LocaleStatus::Translated),
            make_region("Bonjour stray", "fr", LocaleStatus::Fallback),
        ];
        let ctx = GlossaContext {
            regions: &regions,
            declared_page_lang: "en",
        };
        let violations = audit_language(Some(&ctx));
        let parts: Vec<_> = violations
            .iter()
            .filter(|v| v.rule == "WCAG-3.1.2")
            .collect();
        assert_eq!(parts.len(), 1);
        assert!(parts[0].description.contains("Bonjour stray"));
    }

    #[test]
    fn language_silent_when_declared_lang_matches_dominant_and_nothing_else_differs() {
        let regions = vec![make_region("Hello", "en", LocaleStatus::Translated)];
        let ctx = GlossaContext {
            regions: &regions,
            declared_page_lang: "en",
        };
        assert!(audit_language(Some(&ctx)).is_empty());
    }

    #[test]
    fn audit_rendered_composes_string_and_rendered_checks_without_changing_audit_html() {
        let html = r#"<!DOCTYPE html><html lang="en"><body><h1>Title</h1><button id="ok">Submit</button></body></html>"#;
        let string_only = audit_html(html);
        let rendered = audit_rendered(html, 1280, 800, None);
        assert!(rendered.total_checks > string_only.total_checks);
        assert!(rendered.violations.len() >= string_only.violations.len());
    }

    #[test]
    fn audit_rendered_counts_a_language_check_only_when_glossa_is_supplied() {
        let html = r#"<html lang="en"><body><p>hi</p></body></html>"#;
        let without = audit_rendered(html, 800, 600, None);
        let regions = vec![make_region("hi", "en", LocaleStatus::Translated)];
        let ctx = GlossaContext {
            regions: &regions,
            declared_page_lang: "en",
        };
        let with = audit_rendered(html, 800, 600, Some(ctx));
        assert_eq!(with.total_checks, without.total_checks + 1);
    }
}
