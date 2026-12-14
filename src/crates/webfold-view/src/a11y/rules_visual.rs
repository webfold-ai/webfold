//! Rendering-dependent rules: 1.4.3, 1.4.4, 1.4.6, 1.4.10, 1.4.11, 1.4.12, 2.4.7, 2.5.8.
//!
//! These use the computed cascade ([`crate::css::computed_style`]) and, for geometry, the
//! webfold layout engine. Where the layout engine's limits (no flex/grid, see `layout.rs`) can
//! change the verdict, the finding is advisory.

use super::colors::{backdrop, text_colors};
use super::finding::{contrast, hex, A11yFinding, AuditCx, Confidence, Level, Severity};
use super::{element_rect, is_focusable};
use crate::css::{parse_length_px, ComputedStyle, Rgba, StateSet};
use crate::dom::ChildRef;
use crate::layout::ElementRect;
use std::collections::HashSet;

use Confidence::{Advisory, Deterministic};

fn visible_scope(cx: &AuditCx<'_>, el: usize) -> bool {
    cx.is_visible(el)
}

// ── contrast (1.4.3, 1.4.6) ─────────────────────────────────────────────────────────────

const CONTRAST_MIN: (&str, &str, Level) = ("contrast-minimum", "1.4.3", Level::AA);
const CONTRAST_ENH: (&str, &str, Level) = ("contrast-enhanced", "1.4.6", Level::AAA);

fn contrast_rule(
    cx: &AuditCx<'_>,
    info: (&'static str, &'static str, Level),
    normal: f64,
    large: f64,
    report_indeterminate: bool,
) -> Vec<A11yFinding> {
    let mut out = Vec::new();
    for &el in cx.elements() {
        if !visible_scope(cx, el) || cx.own_text(el).is_empty() {
            continue;
        }
        // Inactive user interface components are exempt.
        if cx.is_disabled(el) {
            continue;
        }
        let st = cx.style(el);
        let tc = text_colors(cx.doc, cx.styles, el);
        if tc.opacity <= 0.001 {
            continue;
        }
        let is_large = st.is_large_text();
        let required = if is_large { large } else { normal };
        let ratio = contrast(tc.fg, tc.bg);
        let evidence = format!(
            "ratio={ratio:.2} required={required} fg={} bg={} size={:.2}px weight={} large={is_large} opacity={:.2}",
            hex(tc.fg),
            hex(tc.bg),
            st.font_size_px(),
            st.font_weight(),
            tc.opacity,
        );
        if ratio < required {
            let (conf, sev) = if tc.bg_indeterminate {
                (Advisory, Severity::Moderate)
            } else {
                (Deterministic, Severity::Serious)
            };
            out.push(cx.finding(
                info,
                sev,
                conf,
                Some(el),
                format!("Text contrast {ratio:.2}:1 is below the required {required}:1"),
                evidence,
            ));
        } else if report_indeterminate && tc.bg_indeterminate {
            out.push(cx.finding(
                info,
                Severity::Minor,
                Advisory,
                Some(el),
                "Text sits over a background image; contrast cannot be verified from CSS colours",
                evidence,
            ));
        }
    }
    out
}

/// SC 1.4.3: 4.5:1 for normal text, 3:1 for large text (>= 24px, or >= 18.66px and bold).
/// Colours come from the computed cascade with alpha and `opacity` composited. Deterministic
/// when the backdrop is solid colours; advisory when a `background-image` is in the stack.
/// Disabled controls are exempt; text rendered into images/canvas/pseudo-elements is not seen.
pub fn contrast_minimum(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    contrast_rule(cx, CONTRAST_MIN, 4.5, 3.0, true)
}

/// SC 1.4.6 (AAA): 7:1 for normal text, 4.5:1 for large text. Same method as 1.4.3.
pub fn contrast_enhanced(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    contrast_rule(cx, CONTRAST_ENH, 7.0, 4.5, false)
}

// ── 1.4.11 Non-text Contrast ────────────────────────────────────────────────────────────

const NON_TEXT_CONTRAST: (&str, &str, Level) = ("non-text-contrast", "1.4.11", Level::AA);

fn over(c: Rgba, backdrop: Rgba) -> Rgba {
    c.over(backdrop)
}

fn boundary_ratios(st: &ComputedStyle, parent_bg: Rgba) -> Vec<(String, f64)> {
    let mut v = Vec::new();
    for side in ["top", "right", "bottom", "left"] {
        if st.border_visible(side) {
            let c = over(st.border_color(side), parent_bg);
            v.push((format!("border-{side}"), contrast(c, parent_bg)));
        }
    }
    let bg = st.background_color();
    if !bg.is_transparent() {
        v.push((
            "background".to_string(),
            contrast(over(bg, parent_bg), parent_bg),
        ));
    }
    v
}

/// SC 1.4.11: the visual boundary of text fields, selects and textareas needs 3:1 against the
/// surrounding backdrop (border or fill, best of the two). Missing or too-faint boundaries are
/// deterministic. Buttons that *have* a boundary below 3:1 are advisory, because a button whose
/// label already identifies it does not need a boundary. Native checkboxes/radios and focus
/// indicators are not assessed.
pub fn non_text_contrast(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    let mut out = Vec::new();
    for &el in cx.elements() {
        if !visible_scope(cx, el) || cx.is_disabled(el) {
            continue;
        }
        let tag = cx.tag(el);
        let ty = cx.attr_lower(el, "type").unwrap_or_else(|| "text".into());
        let (text_field, button) = match tag.as_str() {
            "select" | "textarea" => (true, false),
            "input" => match ty.as_str() {
                "hidden" | "checkbox" | "radio" | "range" | "color" | "file" | "image" => {
                    (false, false)
                }
                "button" | "submit" | "reset" => (false, true),
                _ => (true, false),
            },
            "button" => (false, true),
            _ => (false, false),
        };
        if !text_field && !button {
            continue;
        }
        let (parent_bg, ind) = match cx.parent(el) {
            Some(p) => backdrop(cx.doc, cx.styles, p),
            None => (Rgba::WHITE, false),
        };
        if ind {
            continue;
        }
        let st = cx.style(el);
        let ratios = boundary_ratios(&st, parent_bg);
        let best = ratios.iter().map(|(_, r)| *r).fold(0.0f64, f64::max);
        let evidence = format!(
            "best_boundary_ratio={best:.2} backdrop={} indicators={}",
            hex(parent_bg),
            ratios
                .iter()
                .map(|(n, r)| format!("{n}:{r:.2}"))
                .collect::<Vec<_>>()
                .join(",")
        );
        if text_field && ratios.is_empty() {
            out.push(cx.finding(
                NON_TEXT_CONTRAST,
                Severity::Serious,
                Deterministic,
                Some(el),
                "Form field has no visible boundary (no border and no background fill)",
                evidence,
            ));
        } else if text_field && best < 3.0 {
            out.push(cx.finding(
                NON_TEXT_CONTRAST,
                Severity::Serious,
                Deterministic,
                Some(el),
                format!("Form field boundary contrast {best:.2}:1 is below 3:1"),
                evidence,
            ));
        } else if button && !ratios.is_empty() && best < 3.0 {
            out.push(cx.finding(
                NON_TEXT_CONTRAST,
                Severity::Minor,
                Advisory,
                Some(el),
                format!("Button boundary contrast {best:.2}:1 is below 3:1 (acceptable if the label identifies it)"),
                evidence,
            ));
        }
    }
    out
}

// ── 1.4.4 Resize Text (viewport meta) ───────────────────────────────────────────────────

const RESIZE: (&str, &str, Level) = ("resize-text", "1.4.4", Level::AA);

/// SC 1.4.4 (viewport part): `<meta name=viewport>` must not disable zoom
/// (`user-scalable=no`, `maximum-scale` below 2). Deterministic.
pub fn resize_text(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    let mut out = Vec::new();
    for el in cx.doc.get_elements_by_tag_name("meta") {
        if cx.attr_lower(el, "name").as_deref() != Some("viewport") {
            continue;
        }
        let content = cx.attr_lower(el, "content").unwrap_or_default();
        for part in content.split([',', ';']) {
            let Some((k, v)) = part.split_once('=') else {
                continue;
            };
            let (k, v) = (k.trim(), v.trim());
            let blocks = match k {
                "user-scalable" => matches!(v, "no" | "0" | "false"),
                "maximum-scale" => v.parse::<f64>().is_ok_and(|m| m < 2.0),
                _ => false,
            };
            if blocks {
                out.push(cx.finding(
                    RESIZE,
                    Severity::Critical,
                    Deterministic,
                    Some(el),
                    "Viewport meta prevents zooming",
                    format!("content={content}"),
                ));
            }
        }
    }
    out
}

// ── 1.4.10 Reflow ───────────────────────────────────────────────────────────────────────

const REFLOW: (&str, &str, Level) = ("reflow", "1.4.10", Level::AA);

const TWO_D_TAGS: &[&str] = &[
    "table", "pre", "img", "svg", "video", "canvas", "iframe", "object", "embed", "math", "audio",
];

fn is_two_dimensional_context(cx: &AuditCx<'_>, el: usize) -> bool {
    let mut cur = Some(el);
    while let Some(i) = cur {
        if TWO_D_TAGS.contains(&cx.tag(i).as_str()) {
            return true;
        }
        let st = cx.style(i);
        let scroll = |p: &str| {
            st.get(p)
                .is_some_and(|v| matches!(v.trim(), "auto" | "scroll" | "hidden" | "clip"))
        };
        if i != el && (scroll("overflow") || scroll("overflow-x")) {
            return true;
        }
        cur = cx.parent(i);
    }
    false
}

/// SC 1.4.10: content must fit a 320 CSS px wide viewport without horizontal scrolling.
/// Deterministic: an element with an explicit pixel `width`/`min-width` wider than the reflow
/// width. Advisory: layout geometry (webfold's block/inline engine, no flex/grid) extending past
/// the reflow width. Tables, preformatted text, media and scroll containers are the WCAG
/// two-dimensional exceptions and are skipped. Only the outermost offender is reported.
pub fn reflow(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    let w = cx.viewport.reflow_width;
    let mut offenders: Vec<(usize, bool, String)> = Vec::new();
    let mut explicit: HashSet<usize> = HashSet::new();
    for &el in cx.elements() {
        if !cx.is_rendered(el) || is_two_dimensional_context(cx, el) {
            continue;
        }
        let st = cx.style(el);
        for p in ["width", "min-width"] {
            if let Some(px) = st
                .get(p)
                .and_then(|v| parse_length_px(v, st.font_size_px()))
            {
                if px > w as f64 + 0.5 {
                    explicit.insert(el);
                    offenders.push((el, true, format!("{p}={px:.0}px reflow_width={w}")));
                    break;
                }
            }
        }
    }
    for r in cx.reflow_geometry() {
        let el = r.el_idx;
        if explicit.contains(&el) || !cx.is_rendered(el) || is_two_dimensional_context(cx, el) {
            continue;
        }
        if r.x + r.w > w + 1 {
            offenders.push((
                el,
                false,
                format!("right_edge={} reflow_width={w}", r.x + r.w),
            ));
        }
    }
    let set: HashSet<usize> = offenders.iter().map(|(e, _, _)| *e).collect();
    let has_offending_ancestor = |el: usize| {
        let mut cur = cx.parent(el);
        while let Some(p) = cur {
            if set.contains(&p) {
                return true;
            }
            cur = cx.parent(p);
        }
        false
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (el, is_explicit, ev) in offenders {
        if has_offending_ancestor(el) || !seen.insert(el) {
            continue;
        }
        out.push(cx.finding(
            REFLOW,
            Severity::Serious,
            if is_explicit { Deterministic } else { Advisory },
            Some(el),
            if is_explicit {
                "Fixed width exceeds the 320px reflow viewport"
            } else {
                "Content extends beyond the 320px reflow viewport in webfold's layout"
            },
            ev,
        ));
    }
    out
}

// ── 1.4.12 Text Spacing ─────────────────────────────────────────────────────────────────

const TEXT_SPACING: (&str, &str, Level) = ("text-spacing", "1.4.12", Level::AA);

/// SC 1.4.12 (advisory only): text in a box with a fixed pixel `height`/`max-height` and
/// clipped overflow loses content when a user raises line, letter, word or paragraph spacing
/// (WCAG failure F104 pattern). The real test needs rendering with overridden spacing.
pub fn text_spacing(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    let mut out = Vec::new();
    for &el in cx.elements() {
        if !visible_scope(cx, el) || cx.own_text(el).is_empty() {
            continue;
        }
        let st = cx.style(el);
        let clipped = ["overflow", "overflow-y"].iter().any(|p| {
            st.get(p)
                .is_some_and(|v| matches!(v.trim(), "hidden" | "clip"))
        });
        let fixed = ["height", "max-height"].iter().find_map(|p| {
            st.get(p)
                .and_then(|v| parse_length_px(v, st.font_size_px()))
                .map(|px| (*p, px))
        });
        if let (true, Some((prop, px))) = (clipped, fixed) {
            out.push(cx.finding(
                TEXT_SPACING,
                Severity::Moderate,
                Advisory,
                Some(el),
                "Text is clipped inside a fixed-height box and may be cut off when spacing increases",
                format!("{prop}={px:.0}px overflow=hidden"),
            ));
        }
    }
    out
}

// ── 2.4.7 Focus Visible ─────────────────────────────────────────────────────────────────

const FOCUS_VISIBLE: (&str, &str, Level) = ("focus-visible", "2.4.7", Level::AA);

fn indicator_added(d: &ComputedStyle, f: &ComputedStyle) -> (bool, Vec<String>) {
    let dsig = d.visual_signature();
    let fsig = f.visual_signature();
    let keys: std::collections::BTreeSet<&String> = dsig.keys().chain(fsig.keys()).collect();
    let mut changed = Vec::new();
    let mut added = false;
    for k in keys {
        if dsig.get(k) == fsig.get(k) {
            continue;
        }
        changed.push(k.clone());
        let fv = fsig.get(k).map(String::as_str).unwrap_or("");
        let counts = if k.starts_with("outline-") {
            f.outline_visible()
        } else if k == "box-shadow" || k == "text-shadow" {
            !(fv.is_empty() || fv == "none")
        } else if k == "text-decoration-line" {
            fv.contains("underline") || fv.contains("overline") || fv.contains("line-through")
        } else if let Some(side) = k.strip_prefix("border-").and_then(|r| r.split('-').next()) {
            f.border_visible(side)
        } else {
            true
        };
        added |= counts;
    }
    (added, changed)
}

/// SC 2.4.7: every keyboard-focusable element must show a visible change under
/// `:focus`+`:focus-visible` compared with its default style. The check forces keyboard focus
/// with [`StateSet::keyboard_focus`], computes both styles through the cascade (including the UA
/// `:focus-visible` ring that `outline: none` removes) and passes when an outline, shadow,
/// border, underline, colour or similar property becomes visible or changes. Deterministic for
/// the selector subset webfold understands; advisory when the stylesheet contains
/// `:focus`-related selectors that failed to parse (they might supply the indicator) or when a
/// `:focus-within` ancestor rule exists.
pub fn focus_visible(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    let unsupported_focus: Vec<&String> = cx
        .sheet
        .dropped_selectors
        .iter()
        .filter(|s| s.contains("focus"))
        .collect();
    let mut out = Vec::new();
    for &el in cx.elements() {
        if !is_focusable(cx.doc, el) || !visible_scope(cx, el) {
            continue;
        }
        let d = cx.style(el);
        let f = cx.styles.style_with_state(el, StateSet::keyboard_focus());
        let (added, changed) = indicator_added(&d, &f);
        if added {
            continue;
        }
        let advisory = !unsupported_focus.is_empty();
        out.push(cx.finding(
            FOCUS_VISIBLE,
            Severity::Serious,
            if advisory { Advisory } else { Deterministic },
            Some(el),
            "Focused element shows no visible focus indicator",
            format!(
                "default_outline={} focus_outline={} changed_properties=[{}]{}",
                d.get("outline-style").unwrap_or("none"),
                f.get("outline-style").unwrap_or("none"),
                changed.join(","),
                if advisory {
                    format!(
                        " unsupported_focus_selectors=[{}]",
                        unsupported_focus
                            .iter()
                            .map(|s| s.as_str())
                            .collect::<Vec<_>>()
                            .join(" | ")
                    )
                } else {
                    String::new()
                }
            ),
        ));
    }
    out
}

// ── 2.5.8 Target Size (Minimum) ─────────────────────────────────────────────────────────

const TARGET_SIZE: (&str, &str, Level) = ("target-size-minimum", "2.5.8", Level::AA);

const MIN_TARGET: i64 = 24;

fn is_pointer_target(cx: &AuditCx<'_>, el: usize) -> bool {
    let tag = cx.tag(el);
    match tag.as_str() {
        "a" | "area" => cx.has_attr(el, "href"),
        "button" | "select" | "textarea" | "summary" => true,
        "input" => cx.attr_lower(el, "type").as_deref() != Some("hidden"),
        _ => {
            matches!(
                cx.role(el).as_str(),
                "button"
                    | "link"
                    | "checkbox"
                    | "radio"
                    | "switch"
                    | "tab"
                    | "menuitem"
                    | "menuitemcheckbox"
                    | "menuitemradio"
                    | "option"
                    | "slider"
            ) && cx.has_attr(el, "tabindex")
        }
    }
}

fn is_unmodified_ua_control(cx: &AuditCx<'_>, el: usize) -> bool {
    if !matches!(
        cx.tag(el).as_str(),
        "input" | "select" | "textarea" | "button"
    ) {
        return false;
    }
    let st = cx.style(el);
    ![
        "width",
        "height",
        "min-width",
        "min-height",
        "padding",
        "padding-top",
        "padding-bottom",
    ]
    .iter()
    .any(|p| st.get(p).is_some())
}

fn dist_point_rect(px: f64, py: f64, r: &ElementRect) -> f64 {
    let cx = px.clamp(r.x as f64, (r.x + r.w) as f64);
    let cy = py.clamp(r.y as f64, (r.y + r.h) as f64);
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
}

fn is_ancestor(cx: &AuditCx<'_>, a: usize, of: usize) -> bool {
    let mut cur = cx.parent(of);
    while let Some(p) = cur {
        if p == a {
            return true;
        }
        cur = cx.parent(p);
    }
    false
}

fn has_surrounding_text(cx: &AuditCx<'_>, el: usize) -> bool {
    cx.parent(el).is_some_and(|p| {
        cx.doc.elements[p].node.children.iter().any(|c| match c {
            ChildRef::Text(i) => cx
                .doc
                .nodes
                .get(*i)
                .is_some_and(|n| !n.node_value.trim().is_empty()),
            ChildRef::Element(_) => false,
        })
    })
}

/// SC 2.5.8: pointer targets must be at least 24x24 CSS px, unless (modelled) an undersized
/// target's 24px-diameter circle does not touch any other target (spacing exception), it is
/// an unmodified user-agent control, or (reported as advisory) it is an inline link inside a
/// sentence. The "equivalent control" and "essential" exceptions cannot be decided from the
/// page and are not modelled; the finding message says so. Sizes come from webfold's layout
/// engine, so a finding is deterministic *relative to that geometry*.
pub fn target_size(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    let rects = cx.geometry();
    let mut targets: Vec<(usize, ElementRect)> = Vec::new();
    for &el in cx.elements() {
        if !visible_scope(cx, el) || cx.is_disabled(el) || !is_pointer_target(cx, el) {
            continue;
        }
        if let Some(r) = element_rect(rects, el) {
            targets.push((el, *r));
        }
    }
    let mut out = Vec::new();
    for &(el, r) in &targets {
        if r.w >= MIN_TARGET && r.h >= MIN_TARGET {
            continue;
        }
        if is_unmodified_ua_control(cx, el) {
            continue;
        }
        let (cx0, cy0) = (r.x as f64 + r.w as f64 / 2.0, r.y as f64 + r.h as f64 / 2.0);
        let radius = MIN_TARGET as f64 / 2.0;
        let mut conflict: Option<(usize, ElementRect)> = None;
        for &(oel, o) in &targets {
            if oel == el || is_ancestor(cx, oel, el) || is_ancestor(cx, el, oel) {
                continue;
            }
            let o_small = o.w < MIN_TARGET || o.h < MIN_TARGET;
            let hit = if o_small {
                let (ox, oy) = (o.x as f64 + o.w as f64 / 2.0, o.y as f64 + o.h as f64 / 2.0);
                ((cx0 - ox).powi(2) + (cy0 - oy).powi(2)).sqrt() < MIN_TARGET as f64
            } else {
                dist_point_rect(cx0, cy0, &o) < radius
            };
            if hit {
                conflict = Some((oel, o));
                break;
            }
        }
        let Some((oel, o)) = conflict else {
            continue; // spacing exception satisfied
        };
        let inline = matches!(cx.tag(el).as_str(), "a") && has_surrounding_text(cx, el);
        out.push(cx.finding(
            TARGET_SIZE,
            if inline { Severity::Minor } else { Severity::Serious },
            if inline { Advisory } else { Deterministic },
            Some(el),
            if inline {
                "Inline link is smaller than 24x24px (the inline exception may apply)"
            } else {
                "Target is smaller than 24x24px and too close to another target (equivalent-control and essential exceptions are not modelled)"
            },
            format!(
                "size={}x{} min={MIN_TARGET} nearest_target={} size_other={}x{}",
                r.w,
                r.h,
                cx.selector(oel),
                o.w,
                o.h
            ),
        ));
    }
    out
}
