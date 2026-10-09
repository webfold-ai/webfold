//! webfold accessibility (a11y) — computed-render accessibility primitives for WCAG audits.
//!
//! `ptyktos-qa` audits accessibility today by regexing raw HTML strings
//! (`agent::invariant::audit_html`) — enough for "does this `<img>` tag have an `alt=` attribute"
//! but nothing that needs a real rendered page: computed color (inheritance/cascade resolved,
//! not just an element's own inline style), real element geometry (post-layout position/size,
//! not markup order), or keyboard focus order (which needs the DOM's actual tabindex/native-
//! focusability rules, not a regex over `<input>` tags). webfold already has the cascade
//! (`crate::css`), the box-model layout engine (`crate::layout`), and the real parsed DOM
//! (`crate::dom::Document`) those checks need — this module is the missing glue that turns
//! those into a11y-shaped answers. It is a pure Rust API (no new CDP/WebSocket methods): a
//! consuming crate is expected to call these functions directly against a `Document` it already
//! has (e.g. `webfold::headless::Page::document`), not drive them over the wire.
//!
//! Four pieces, each keyed to the WCAG success criteria it serves:
//!
//! 1. **Computed contrast colors** ([`effective_colors`], SC 1.4.3/1.4.11) — the actual rendered
//!    foreground/background for an element, walking up the ancestor chain for whichever of
//!    `color`/`background` the element didn't set itself (CSS `color` inherits; `background`
//!    doesn't, but an element with no background paints through to its nearest ancestor's, which
//!    is what a viewer's eye — and a contrast checker — actually sees). Feed the result into a
//!    WCAG contrast-ratio function; [`contrast_ratio`] is provided for convenience (it mirrors,
//!    but does not depend on, `ptyktos-qa`'s existing `agent::invariant::contrast_ratio`).
//!
//! 2. **Element geometry** — re-exported from `crate::layout`: [`layout::ElementRect`] and
//!    [`layout::layout_page_with_geometry`] (SC 2.5.8/2.4.11/1.4.10). See that struct's doc
//!    comment for exactly which elements do/don't get a rect (short version: every block-level
//!    element and every replaced element/`input`/`button`/`select`/`textarea`/`img` always does;
//!    a plain inline wrapper like `<a>`/`<span>` does if it directly contains text or a replaced
//!    child). [`element_rect`] and [`rects_overlap`] are small lookup/overlap helpers over the
//!    `Vec<ElementRect>` that function returns.
//!
//! 3. **Keyboard Tab-traversal** ([`focusable_elements`], [`drive_tab_traversal`], SC 2.1.1/
//!    2.1.2/2.4.3/2.4.7) — computes the DOM's actual Tab order (native-focusable tags +
//!    `tabindex`, sorted per the HTML spec: positive `tabindex` ascending first, then
//!    `tabindex="0"`/natively-focusable elements in document order, negative `tabindex` excluded)
//!    and walks it `steps` times, recording a [`FocusStop`] per stop (element, role, accessible
//!    name, rect, and a heuristic "still inside the same dialog/modal region" flag). **This is a
//!    static computation, not a live re-execution of the page**: webfold's CDP layer
//!    (`crate::cdp`) currently accepts `Input.dispatchKeyEvent` as a documented no-op (it returns
//!    `{}` for client compatibility but does not move any focus state), and `Page.captureScreenshot`
//!    currently returns "unsupported" — so a caller wanting real before/after focus-ring
//!    screenshots per stop needs to pair each [`FocusStop`] with its own render (via
//!    `layout::layout_page`/`render::png_io::ops_to_png` today, or `Page.captureScreenshot` once
//!    that's wired up) rather than expecting this module to have already taken one. What this
//!    module *does* verify without any live execution: whether the DOM's own tab order ever lets
//!    focus leave a `role="dialog"`/`role="alertdialog"`/`<dialog>` ancestor it started inside —
//!    a real, common "modal trap" bug class that's fully static (see [`drive_tab_traversal`]'s
//!    doc comment for what this heuristic can't catch: a trap enforced purely by a `keydown`
//!    handler re-focusing an element, which needs live JS execution this module doesn't do).
//!
//! 4. **ARIA role validity + accessible name** ([`check_role`], [`accessible_name`], SC 4.1.2) —
//!    genuinely new: nothing in this codebase validated a `role="..."` attribute against the
//!    WAI-ARIA taxonomy or computed an accessible name before. [`check_role`] validates a
//!    `role` attribute's first recognized token against [`NON_ABSTRACT_ROLES`]/[`ABSTRACT_ROLES`]
//!    (WAI-ARIA 1.2's role taxonomy, abstract roles flagged separately since the spec says they
//!    must never be used directly in markup). [`accessible_name`] implements the W3C accname
//!    algorithm's priority order — `aria-labelledby` > `aria-label` > native labeling (`<label
//!    for>`/implicit `<label>` wrapping, `<img alt>`, button/link/`summary` text content, submit/
//!    reset/image `<input>` value/alt) > `title` — structurally correct but not spec-complete;
//!    see that function's doc comment for exactly what's covered and what isn't (fieldset/
//!    legend, table/caption, and the full accname "embedded control" recursion are not).

use crate::css::Stylesheet;
use crate::layout::{self, BoxStyle, Color, ElementRect};
use crate::dom::Document;
use std::collections::HashMap;

// ─────────────────────────────────────────────────────────────────────────────
// §1. COMPUTED CONTRAST COLORS — SC 1.4.3 Contrast Minimum, 1.4.11 Non-text Contrast
// ─────────────────────────────────────────────────────────────────────────────

/// Walk `el_idx` and its ancestors for the first resolved `BoxStyle` field `extract` returns
/// `Some` for — the shared "own style, else nearest ancestor's" resolution both `color`
/// (inherits in real CSS) and `background`/`background-color` (doesn't inherit, but an element
/// with none paints through to whatever's behind it, which is the ancestor chain) need for an
/// *effective*, actually-rendered value rather than just this element's own declaration.
fn ancestor_style_value(
    doc: &Document,
    sheet: &Stylesheet,
    el_idx: usize,
    extract: impl Fn(&BoxStyle) -> Option<Color>,
) -> Option<Color> {
    let mut cursor = Some(el_idx);
    while let Some(idx) = cursor {
        let style = layout::resolve_style(doc, idx, sheet);
        if let Some(c) = extract(&style) {
            return Some(c);
        }
        cursor = doc.elements.get(idx).and_then(|e| e.node.parent);
    }
    None
}

/// The effective (as-rendered) foreground/background `Color` pair for `el_idx` — the real link
/// between webfold's CSS cascade and a WCAG contrast check. Neither color is read from `el_idx`'s
/// own resolved style alone: `color` inherits in real CSS, so an element with no `color`
/// declaration of its own shows its nearest ancestor's; `background` doesn't inherit, but an
/// element with no `background` of its own paints transparently through to whatever's behind
/// it — visually, and for contrast purposes, that IS its effective background. Both walk up
/// [`Document`]'s parent chain (`node.parent`) via [`ancestor_style_value`], re-resolving the
/// cascade at each ancestor, until a `Some` is found or the root is exhausted.
///
/// Defaults when no ancestor (including the root) declares either: foreground `Color(0, 0, 0)`
/// (black) and background `Color(255, 255, 255)` (white) — the same defaults `render.rs`'s
/// `Ink::Text`/`Ink::Paper` palette entries use, so "no CSS at all" reports the same colors this
/// engine would actually paint.
pub fn effective_colors(doc: &Document, sheet: &Stylesheet, el_idx: usize) -> (Color, Color) {
    let fg = ancestor_style_value(doc, sheet, el_idx, |s| s.text_color).unwrap_or(Color(0, 0, 0));
    let bg =
        ancestor_style_value(doc, sheet, el_idx, |s| s.background).unwrap_or(Color(255, 255, 255));
    (fg, bg)
}

/// WCAG 2.1 relative-luminance contrast ratio between two colors — range `[1.0, 21.0]`, higher is
/// more contrast. `ptyktos-qa`'s `agent::invariant` module already implements this exact formula
/// as `contrast_ratio(fg: (u8,u8,u8), bg: (u8,u8,u8)) -> f32`; it is duplicated here (webfold does
/// not, and should not, depend on ptyktos-qa) purely so this module's contrast primitives are
/// independently testable. A caller already wired to that sibling function can pass
/// `(fg.0, fg.1, fg.2)`/`(bg.0, bg.1, bg.2)` from [`effective_colors`]'s result into it
/// interchangeably — same formula, same output.
pub fn contrast_ratio(fg: Color, bg: Color) -> f32 {
    fn channel_luminance(c: u8) -> f32 {
        let v = c as f32 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    }
    fn relative_luminance(c: Color) -> f32 {
        0.2126 * channel_luminance(c.0)
            + 0.7152 * channel_luminance(c.1)
            + 0.0722 * channel_luminance(c.2)
    }
    let l1 = relative_luminance(fg);
    let l2 = relative_luminance(bg);
    let (lighter, darker) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
    (lighter + 0.05) / (darker + 0.05)
}

// ─────────────────────────────────────────────────────────────────────────────
// §2. ELEMENT GEOMETRY — SC 2.5.8 Target Size Minimum, 2.4.11 Focus Not Obscured, 1.4.10 Reflow
// ─────────────────────────────────────────────────────────────────────────────
//
// The rects themselves come from `crate::layout`: `ElementRect` (re-exported below) and
// `layout_page_with_geometry` (call that directly — it's already public on `layout`). These two
// helpers are the small lookup/overlap conveniences a consumer needs on top of the `Vec` it
// returns.

pub use crate::layout::ElementRect as ElementGeometry;

/// First rect in `rects` (as returned by [`layout::layout_page_with_geometry`]) belonging to
/// `el_idx`, or `None` if that element never painted anything of its own — see [`ElementRect`]'s
/// doc comment for exactly which elements do/don't get one.
pub fn element_rect(rects: &[ElementRect], el_idx: usize) -> Option<&ElementRect> {
    rects.iter().find(|r| r.el_idx == el_idx)
}

/// Do two rendered element rects overlap at all (axis-aligned, any nonzero intersection area
/// counts)? Serves SC 2.4.11 Focus Not Obscured — check this between a sticky/fixed header's
/// rect and the currently-focused element's rect from a [`FocusStop`].
pub fn rects_overlap(a: &ElementRect, b: &ElementRect) -> bool {
    let a_x1 = a.x + a.w;
    let a_y1 = a.y + a.h;
    let b_x1 = b.x + b.w;
    let b_y1 = b.y + b.h;
    a.x < b_x1 && b.x < a_x1 && a.y < b_y1 && b.y < a_y1
}

// ─────────────────────────────────────────────────────────────────────────────
// §3. KEYBOARD TAB-TRAVERSAL — SC 2.1.1 Keyboard, 2.1.2 No Keyboard Trap,
// 2.4.3 Focus Order, 2.4.7 Focus Visible
// ─────────────────────────────────────────────────────────────────────────────

/// Explicit `tabindex="N"` on `el_idx`, parsed as an integer, or `None` if the attribute is
/// absent or unparseable (an unparseable value is treated as absent, matching the HTML spec's
/// "invalid value default" for `tabindex`, not as a hard error).
pub fn tab_index(doc: &Document, el_idx: usize) -> Option<i64> {
    doc.elements
        .get(el_idx)?
        .attr("tabindex")?
        .trim()
        .parse::<i64>()
        .ok()
}

/// Is `el_idx` one of the HTML tags that's focusable by default, with no `tabindex` needed?
/// Covers the common native set: `a`/`area` with `href`, `button`, `select`, `textarea`, `input`
/// (any `type` except `hidden`), and `[contenteditable]` (any value other than the literal string
/// `"false"`). Excluded regardless of tag: an element with a `disabled` or `hidden` attribute.
///
/// **Not covered** (a known, documented gap, not a bug): `audio`/`video` with `controls`,
/// `iframe`, and `details`/`summary`'s native focus behavior (the `<summary>` is focusable, not
/// the `<details>` — this function doesn't special-case either). A page relying on these for
/// keyboard access won't show up correctly in [`focusable_elements`]'s computed order.
pub fn is_natively_focusable(doc: &Document, el_idx: usize) -> bool {
    let Some(el) = doc.elements.get(el_idx) else {
        return false;
    };
    if el.attr("disabled").is_some() || el.attr("hidden").is_some() {
        return false;
    }
    if let Some(ce) = el.attr("contenteditable") {
        if !ce.eq_ignore_ascii_case("false") {
            return true;
        }
    }
    match el.tag_name.to_ascii_lowercase().as_str() {
        "a" | "area" => el.attr("href").is_some(),
        "button" | "select" | "textarea" => true,
        "input" => !el
            .attr("type")
            .is_some_and(|t| t.eq_ignore_ascii_case("hidden")),
        _ => false,
    }
}

/// Is `el_idx` reachable by the Tab key at all — natively focusable, or made focusable by an
/// explicit non-negative `tabindex`? A negative `tabindex` (`tabindex="-1"`) is explicitly
/// excluded: such an element is programmatically focusable (a real page can still `.focus()` it)
/// but is never a Tab stop, matching the HTML spec.
pub fn is_focusable(doc: &Document, el_idx: usize) -> bool {
    match tab_index(doc, el_idx) {
        Some(t) if t < 0 => false,
        Some(_) => true,
        None => is_natively_focusable(doc, el_idx),
    }
}

/// The document's real Tab order: every element [`is_focusable`] returns true for, sorted per the
/// HTML spec's `tabindex` algorithm — elements with a **positive** `tabindex` first, ascending by
/// that value (ties broken by document order, since the initial per-element scan below already
/// visits `doc`'s tree in document order and the sort is stable), followed by every
/// `tabindex="0"`-or-natively-focusable element in plain document order. A negative `tabindex`
/// element is skipped entirely (see [`is_focusable`]).
///
/// **Known gap**: doesn't account for CSS-driven invisibility. webfold's layout engine
/// (`crate::layout`) doesn't parse the `display` property at all and doesn't resolve
/// `visibility`, so an element hidden via `style="display:none"`/`visibility:hidden` (as opposed
/// to the HTML `hidden` attribute, which IS checked) still appears in this order — a real browser
/// would exclude it. Only elements under a hard-coded non-rendering tag (`script`/`style`/`head`/
/// `title`/`meta`/`link`/`noscript`/`template` — see `layout::display_for`) are excluded that way
/// instead; this function doesn't currently apply that filter either, so a focusable element
/// physically inside e.g. a `<template>` (unusual, but legal markup) could still appear. Treat
/// this as "the DOM's raw tab order," not "the exact order a real browser would use."
pub fn focusable_elements(doc: &Document) -> Vec<usize> {
    let Some(root) = doc.document_element else {
        return Vec::new();
    };
    let mut positives: Vec<(usize, i64)> = Vec::new();
    let mut zeros: Vec<usize> = Vec::new();
    doc.walk_children(root, &mut |idx, _el| {
        if !is_focusable(doc, idx) {
            return;
        }
        match tab_index(doc, idx) {
            Some(t) if t > 0 => positives.push((idx, t)),
            _ => zeros.push(idx),
        }
    });
    positives.sort_by_key(|&(_, t)| t);
    positives
        .into_iter()
        .map(|(idx, _)| idx)
        .chain(zeros)
        .collect()
}

/// Which way a simulated Tab press moves through [`focusable_elements`]'s order — `Forward` for
/// Tab, `Backward` for Shift+Tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabDirection {
    Forward,
    Backward,
}

/// One recorded stop in a [`TabTrace`] — everything a consumer needs to judge that stop against
/// SC 2.4.3 Focus Order / 2.4.7 Focus Visible / 4.1.2 Name Role Value without re-deriving it.
#[derive(Debug, Clone)]
pub struct FocusStop {
    pub step: usize,
    pub direction: TabDirection,
    pub el_idx: usize,
    /// Lowercase tag name, e.g. `"button"`.
    pub tag: String,
    /// A best-effort human-readable locator — `#id` if `el_idx` has one, else the bare tag name.
    /// NOT guaranteed to be a unique/round-trippable CSS selector (two `<button>`s with no id
    /// produce the same hint) — for trace-reading and log output, not for re-querying the DOM.
    pub selector_hint: String,
    /// Explicit `role="..."` if valid, else the tag's implicit ARIA role, else `"generic"`. See
    /// [`check_role`]/[`accessible_name`]'s doc comments for exactly what's covered.
    pub role: String,
    pub accessible_name: String,
    /// This element's rendered bounding box, if it has one — see [`ElementRect`] for coverage.
    pub rect: Option<ElementRect>,
    /// True iff this stop's nearest `role="dialog"`/`role="alertdialog"`/`<dialog>` ancestor (if
    /// any) is the same element the trace started inside — see [`TabTrace::possible_trap`].
    pub in_starting_region: bool,
}

/// The result of [`drive_tab_traversal`]: the stop-by-stop trace plus a heuristic keyboard-trap
/// signal. This module makes the trace; it deliberately does NOT make a pass/fail call on it (see
/// the module doc comment) — a consumer like ptyktos-qa does that, e.g. by diffing before/after
/// focus-ring screenshots per [`FocusStop`].
#[derive(Debug, Clone)]
pub struct TabTrace {
    pub stops: Vec<FocusStop>,
    /// See [`drive_tab_traversal`]'s doc comment: `true` only when the trace started inside a
    /// `role="dialog"`/`role="alertdialog"`/`<dialog>` ancestor and never left it across every
    /// recorded stop. `false` for a page with no such ancestor at the start, even if a real
    /// runtime trap exists there — this is a static, DOM-order-only heuristic, not proof of
    /// absence.
    pub possible_trap: bool,
    pub trap_reason: Option<String>,
}

/// The nearest `role="dialog"`/`role="alertdialog"`/`<dialog>` ancestor of `el_idx` (inclusive of
/// `el_idx` itself), or `None` if it isn't inside one.
fn nearest_dialog_ancestor(doc: &Document, el_idx: usize) -> Option<usize> {
    let mut cursor = Some(el_idx);
    while let Some(idx) = cursor {
        if let Some(el) = doc.elements.get(idx) {
            let is_dialog_tag = el.tag_name.eq_ignore_ascii_case("dialog");
            let is_dialog_role = el
                .attr("role")
                .map(|r| {
                    let r = r.to_ascii_lowercase();
                    r == "dialog" || r == "alertdialog"
                })
                .unwrap_or(false);
            if is_dialog_tag || is_dialog_role {
                return Some(idx);
            }
        }
        cursor = doc.elements.get(idx).and_then(|e| e.node.parent);
    }
    None
}

/// Best-effort locator: `#id` if present, else the bare lowercase tag name. See
/// [`FocusStop::selector_hint`] for what this is (and isn't) good for.
pub fn describe_selector(doc: &Document, el_idx: usize) -> String {
    match doc.elements.get(el_idx) {
        Some(el) => match &el.id {
            Some(id) => format!("#{id}"),
            None => el.tag_name.to_ascii_lowercase(),
        },
        None => String::new(),
    }
}

/// Simulate `steps` Tab (or Shift+Tab, per `direction`) presses starting from the first (or
/// last, for `Backward`) element in [`focusable_elements`]'s computed order, wrapping around
/// cyclically past either end — matching a real browser's Tab behavior within a single page (no
/// iframe/multi-document traversal). `rects` should be a prior [`layout::layout_page_with_geometry`]
/// call's geometry output for the same `doc` (pass an empty slice if geometry isn't needed —
/// every [`FocusStop::rect`] will just be `None`).
///
/// **What this is and isn't**: this is a *static* traversal over the DOM's own computed tab
/// order — it does not execute the page's JavaScript, so it cannot observe a `keydown` handler
/// that calls `.focus()` to pull the cursor back (a real, common way pages implement an
/// *intentional* focus trap for a modal, and an all-too-common way they implement an
/// *unintentional* one). What it CAN and DOES catch without any live execution: whether the tab
/// order itself ever lets focus escape a `role="dialog"`/`role="alertdialog"`/`<dialog>` ancestor
/// it started inside — if every element in that ancestor's subtree is what's left of the tab
/// order (nothing outside it to wrap around to), no amount of correct JS can un-trap it, because
/// there's nowhere else in the DOM to send focus. That specific, fully-static bug class is what
/// [`TabTrace::possible_trap`] flags. Pair this with `Input.dispatchKeyEvent`/
/// `Page.captureScreenshot` (see the module doc comment for both methods' current status in
/// `crate::cdp`) for a live, JS-observing check on top of this one.
pub fn drive_tab_traversal(
    doc: &Document,
    rects: &[ElementRect],
    steps: usize,
    direction: TabDirection,
) -> TabTrace {
    let order = focusable_elements(doc);
    if order.is_empty() {
        return TabTrace {
            stops: Vec::new(),
            possible_trap: false,
            trap_reason: Some("no focusable elements on the page".to_string()),
        };
    }
    let rect_by_idx: HashMap<usize, ElementRect> = rects.iter().map(|r| (r.el_idx, *r)).collect();
    let n = order.len() as i64;
    let mut pos: i64 = match direction {
        TabDirection::Forward => 0,
        TabDirection::Backward => n - 1,
    };
    let start_region = nearest_dialog_ancestor(doc, order[pos.rem_euclid(n) as usize]);
    let mut consecutive_in_region = 0usize;
    let mut stops = Vec::with_capacity(steps);
    for step in 0..steps {
        let idx = order[pos.rem_euclid(n) as usize];
        let region = nearest_dialog_ancestor(doc, idx);
        let in_starting_region = start_region.is_some() && region == start_region;
        if in_starting_region {
            consecutive_in_region += 1;
        } else {
            consecutive_in_region = 0;
        }
        let tag = doc
            .elements
            .get(idx)
            .map(|e| e.tag_name.to_ascii_lowercase())
            .unwrap_or_default();
        stops.push(FocusStop {
            step,
            direction,
            el_idx: idx,
            tag,
            selector_hint: describe_selector(doc, idx),
            role: effective_role(doc, idx),
            accessible_name: accessible_name(doc, idx),
            rect: rect_by_idx.get(&idx).copied(),
            in_starting_region,
        });
        pos += match direction {
            TabDirection::Forward => 1,
            TabDirection::Backward => -1,
        };
    }
    let possible_trap = start_region.is_some() && steps > 0 && consecutive_in_region >= steps;
    let trap_reason = if possible_trap {
        Some(format!(
            "focus never left the starting dialog/role=dialog region across all {steps} Tab stops"
        ))
    } else {
        None
    };
    TabTrace {
        stops,
        possible_trap,
        trap_reason,
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §4. ARIA ROLE VALIDITY + ACCESSIBLE NAME — SC 4.1.2 Name, Role, Value
// ─────────────────────────────────────────────────────────────────────────────

/// Every non-abstract WAI-ARIA 1.2 role — widget, composite widget, document structure,
/// landmark, live region, and window roles. This is the set a `role="..."` attribute should
/// actually use; not the full taxonomy (see [`ABSTRACT_ROLES`] for the rest).
pub const NON_ABSTRACT_ROLES: &[&str] = &[
    // Widget roles
    "button",
    "checkbox",
    "gridcell",
    "link",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "option",
    "progressbar",
    "radio",
    "scrollbar",
    "searchbox",
    "separator",
    "slider",
    "spinbutton",
    "switch",
    "tab",
    "tabpanel",
    "textbox",
    "treeitem",
    // Composite widget roles
    "combobox",
    "grid",
    "listbox",
    "menu",
    "menubar",
    "radiogroup",
    "tablist",
    "tree",
    "treegrid",
    // Document structure roles
    "application",
    "article",
    "blockquote",
    "caption",
    "cell",
    "columnheader",
    "definition",
    "deletion",
    "directory",
    "document",
    "emphasis",
    "feed",
    "figure",
    "generic",
    "group",
    "heading",
    "img",
    "insertion",
    "list",
    "listitem",
    "math",
    "meter",
    "none",
    "note",
    "paragraph",
    "presentation",
    "row",
    "rowgroup",
    "rowheader",
    "strong",
    "subscript",
    "superscript",
    "table",
    "term",
    "time",
    "toolbar",
    "tooltip",
    // Landmark roles
    "banner",
    "complementary",
    "contentinfo",
    "form",
    "main",
    "navigation",
    "region",
    "search",
    // Live region roles
    "alert",
    "log",
    "marquee",
    "status",
    "timer",
    // Window roles
    "alertdialog",
    "dialog",
];

/// Abstract WAI-ARIA roles — real entries in the taxonomy, but the spec says they exist purely to
/// organize the role hierarchy and "MUST NOT be used by authors" directly in a `role="..."`
/// attribute. [`check_role`] surfaces these as a distinct `used_abstract` flag rather than lumping
/// them in with a genuinely unrecognized token, since "you used a real-but-forbidden role" and
/// "you used a role that doesn't exist" are different bugs with different fixes.
pub const ABSTRACT_ROLES: &[&str] = &[
    "command",
    "composite",
    "input",
    "landmark",
    "range",
    "roletype",
    "section",
    "sectionhead",
    "select",
    "structure",
    "widget",
    "window",
];

/// Is `token` a real, directly-usable (non-abstract) ARIA role? Case-sensitive — per spec, role
/// tokens are compared case-sensitively and are conventionally all-lowercase; a `role="Button"`
/// is technically invalid, matching real browsers' accessibility-tree behavior.
pub fn is_valid_aria_role(token: &str) -> bool {
    NON_ABSTRACT_ROLES.contains(&token)
}

/// The result of validating one element's `role="..."` attribute against the WAI-ARIA taxonomy.
#[derive(Debug, Clone)]
pub struct RoleCheck {
    pub el_idx: usize,
    /// The raw, unparsed `role` attribute value.
    pub raw: String,
    /// The first space-separated token that's a real, non-abstract role — per spec, a `role`
    /// attribute may list fallback roles space-separated, and the first recognized one wins.
    /// `None` if no token in `raw` is a recognized non-abstract role.
    pub resolved: Option<String>,
    /// `true` iff `resolved.is_some()` — convenience so a caller doesn't need to match on the
    /// `Option` just to ask "is this role attribute valid at all."
    pub valid: bool,
    /// `true` iff every token in `raw` was a recognized role but ALL of them were abstract (so
    /// `valid` is `false`, but this isn't "unrecognized garbage" either — it's a real role used
    /// somewhere the spec forbids it).
    pub used_abstract: bool,
}

/// Validate `el_idx`'s `role` attribute, if it has one. Returns `None` when there's no `role`
/// attribute at all (nothing to check, not a violation — an element with no `role` just gets its
/// implicit role, which this function doesn't second-guess).
pub fn check_role(doc: &Document, el_idx: usize) -> Option<RoleCheck> {
    let el = doc.elements.get(el_idx)?;
    let raw = el.attr("role")?.to_string();
    let mut resolved = None;
    let mut saw_abstract = false;
    for tok in raw.split_whitespace() {
        if is_valid_aria_role(tok) {
            resolved = Some(tok.to_string());
            break;
        }
        if ABSTRACT_ROLES.contains(&tok) {
            saw_abstract = true;
        }
    }
    let valid = resolved.is_some();
    Some(RoleCheck {
        el_idx,
        raw,
        resolved,
        valid,
        used_abstract: saw_abstract && !valid,
    })
}

/// [`check_role`] applied to every element in `doc` that has a `role` attribute at all — the
/// bulk-scan entry point for an audit pass (mirrors the shape of `ptyktos-qa`'s existing
/// `audit_html` invariant checks: one call, every violation back).
pub fn validate_all_roles(doc: &Document) -> Vec<RoleCheck> {
    let mut out = Vec::new();
    if let Some(root) = doc.document_element {
        doc.walk_children(root, &mut |idx, _el| {
            if let Some(rc) = check_role(doc, idx) {
                out.push(rc);
            }
        });
    }
    out
}

/// `el_idx`'s effective ARIA role for display/trace purposes: its own valid explicit `role` if it
/// has one (via [`check_role`]), else a small built-in implicit-role table keyed on tag name
/// (`a[href]`→`link`, `button`→`button`, `nav`→`navigation`, heading tags→`heading`, ...), else
/// the ARIA default `"generic"`. **Not a complete implicit-role mapping** — HTML has dozens of
/// tag/attribute-dependent implicit roles (e.g. `<input type="checkbox">` vs `type="text"`,
/// `<a>` without `href`, table row/cell context); this covers the common interactive/landmark/
/// heading cases relevant to a keyboard/name-role-value audit, not the full HTML-AAM spec.
pub fn effective_role(doc: &Document, el_idx: usize) -> String {
    if let Some(rc) = check_role(doc, el_idx) {
        if let Some(r) = rc.resolved {
            return r;
        }
    }
    implicit_role(doc, el_idx).unwrap_or_else(|| "generic".to_string())
}

fn implicit_role(doc: &Document, el_idx: usize) -> Option<String> {
    let el = doc.elements.get(el_idx)?;
    let tag = el.tag_name.to_ascii_lowercase();
    let role = match tag.as_str() {
        "a" | "area" if el.attr("href").is_some() => "link",
        "button" => "button",
        "input" => match el
            .attr("type")
            .unwrap_or("text")
            .to_ascii_lowercase()
            .as_str()
        {
            "checkbox" => "checkbox",
            "radio" => "radio",
            "range" => "slider",
            "button" | "submit" | "reset" | "image" => "button",
            "search" => "searchbox",
            _ => "textbox",
        },
        "select" => "listbox",
        "textarea" => "textbox",
        "img" => "img",
        "nav" => "navigation",
        "main" => "main",
        "header" => "banner",
        "footer" => "contentinfo",
        "aside" => "complementary",
        "form" => "form",
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "heading",
        "ul" | "ol" => "list",
        "li" => "listitem",
        "table" => "table",
        "article" => "article",
        "dialog" => "dialog",
        _ => return None,
    };
    Some(role.to_string())
}

fn el_attr(doc: &Document, el_idx: usize, key: &str) -> Option<String> {
    doc.elements.get(el_idx)?.attr(key).map(|s| s.to_string())
}

fn non_empty(s: Option<String>) -> Option<String> {
    s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Priority 1 of the accname algorithm: `aria-labelledby` is a space-separated list of element
/// IDs; the accessible name is their `inner_text`, concatenated in listed order and joined with a
/// single space. An ID that doesn't resolve to any element is silently skipped, matching real
/// browser behavior (a dangling reference doesn't error, it just contributes nothing).
fn name_from_labelledby(doc: &Document, el_idx: usize) -> Option<String> {
    let ids = el_attr(doc, el_idx, "aria-labelledby")?;
    let mut parts = Vec::new();
    for id in ids.split_whitespace() {
        if let Some(idx) = doc.get_element_by_id(id) {
            let t = doc.inner_text(idx);
            if !t.is_empty() {
                parts.push(t);
            }
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" "))
    }
}

/// A `<label for="ID">` elsewhere in the document whose `for` matches `el_idx`'s own `id`.
fn label_via_for(doc: &Document, el_idx: usize) -> Option<String> {
    let id = doc.elements.get(el_idx)?.id.clone()?;
    let root = doc.document_element?;
    let mut found = None;
    doc.walk_children(root, &mut |idx, el| {
        if found.is_none()
            && el.tag_name.eq_ignore_ascii_case("label")
            && el.attr("for") == Some(id.as_str())
        {
            found = Some(idx);
        }
    });
    found.map(|idx| doc.inner_text(idx))
}

/// Implicit labeling: `el_idx` is nested inside a `<label>` ancestor (`<label>Name <input></label>`).
/// Walks straight up the parent chain — the nearest enclosing `<label>`, if any.
fn label_via_ancestor(doc: &Document, el_idx: usize) -> Option<String> {
    let mut cursor = doc.elements.get(el_idx).and_then(|e| e.node.parent);
    while let Some(idx) = cursor {
        if let Some(el) = doc.elements.get(idx) {
            if el.tag_name.eq_ignore_ascii_case("label") {
                return Some(doc.inner_text(idx));
            }
        }
        cursor = doc.elements.get(idx).and_then(|e| e.node.parent);
    }
    None
}

/// Priority 3 of the accname algorithm: native HTML labeling mechanisms, tag-dependent.
/// Covers: `<img>`/`<area alt>`; `<input type="submit"|"reset">`'s `value` (falling back to the
/// browser's default "Submit"/"Reset" label text when `value` is absent, matching real browser
/// behavior); `<input type="image" alt>`; `<label for>`/implicit `<label>` wrapping for `<input>`
/// (other types)/`<select>`/`<textarea>`; and `inner_text` for `<button>`/`<a>`/`<summary>`. Any
/// other tag falls through to a generic `<label for>`/ancestor-`<label>` lookup (labels can
/// legally associate with any "labelable" element, not just form controls) before giving up.
///
/// **Not covered**: `<fieldset><legend>` (a fieldset's accessible name from its legend),
/// `<table><caption>`, and the full accname spec's recursive "embedded control" rule (computing a
/// label's own name when it wraps something other than plain text, e.g. `<label><img alt="Name">
/// <input></label>`) — `inner_text` on the label handles the common plain-text case but won't
/// pick up an `alt` on a nested `<img>` used as the label content.
fn name_from_native_labeling(doc: &Document, el_idx: usize) -> Option<String> {
    let el = doc.elements.get(el_idx)?;
    let tag = el.tag_name.to_ascii_lowercase();
    match tag.as_str() {
        "img" | "area" => return el.attr("alt").map(|s| s.to_string()),
        "input" => {
            let ty = el.attr("type").unwrap_or("text").to_ascii_lowercase();
            match ty.as_str() {
                "submit" => return Some(el.attr("value").unwrap_or("Submit").to_string()),
                "reset" => return Some(el.attr("value").unwrap_or("Reset").to_string()),
                "button" => return el.attr("value").map(|s| s.to_string()),
                "image" => return el.attr("alt").map(|s| s.to_string()),
                _ => {}
            }
        }
        "button" | "a" | "summary" => return Some(doc.inner_text(el_idx)),
        _ => {}
    }
    label_via_for(doc, el_idx).or_else(|| label_via_ancestor(doc, el_idx))
}

/// Compute `el_idx`'s accessible name following the W3C accname algorithm's priority order:
/// `aria-labelledby` > `aria-label` > native labeling (see [`name_from_native_labeling`]) >
/// `title` attribute. Returns an empty string if none of those resolve to anything (a real
/// accessible-name computation can also fall back to placeholder/descendant content in a few more
/// cases the full spec covers; this is the structurally-correct core of it, not a byte-for-byte
/// implementation — see the module doc comment).
pub fn accessible_name(doc: &Document, el_idx: usize) -> String {
    non_empty(name_from_labelledby(doc, el_idx))
        .or_else(|| non_empty(el_attr(doc, el_idx, "aria-label")))
        .or_else(|| non_empty(name_from_native_labeling(doc, el_idx)))
        .or_else(|| non_empty(el_attr(doc, el_idx, "title")))
        .unwrap_or_default()
}

// ─────────────────────────────────────────────────────────────────────────────
// §5. TESTS
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod pure_tests {
    use super::*;

    #[test]
    fn contrast_ratio_black_on_white_is_max() {
        let r = contrast_ratio(Color(0, 0, 0), Color(255, 255, 255));
        assert!((r - 21.0).abs() < 0.01, "got {r}");
    }

    #[test]
    fn contrast_ratio_is_symmetric() {
        let a = contrast_ratio(Color(10, 20, 30), Color(200, 200, 200));
        let b = contrast_ratio(Color(200, 200, 200), Color(10, 20, 30));
        assert!((a - b).abs() < 0.001);
    }

    #[test]
    fn contrast_ratio_same_color_is_one() {
        let r = contrast_ratio(Color(100, 100, 100), Color(100, 100, 100));
        assert!((r - 1.0).abs() < 0.01, "got {r}");
    }

    #[test]
    fn valid_aria_roles_accepts_real_roles_rejects_junk() {
        assert!(is_valid_aria_role("button"));
        assert!(is_valid_aria_role("navigation"));
        assert!(is_valid_aria_role("dialog"));
        assert!(!is_valid_aria_role("Button"), "case-sensitive per spec");
        assert!(!is_valid_aria_role("not-a-role"));
        assert!(
            !is_valid_aria_role("widget"),
            "abstract role, not directly usable"
        );
    }

    #[test]
    fn rects_overlap_detects_intersection_and_disjoint() {
        let a = ElementRect {
            el_idx: 0,
            x: 0,
            y: 0,
            w: 100,
            h: 50,
        };
        let b = ElementRect {
            el_idx: 1,
            x: 50,
            y: 25,
            w: 100,
            h: 50,
        };
        let c = ElementRect {
            el_idx: 2,
            x: 200,
            y: 200,
            w: 10,
            h: 10,
        };
        assert!(rects_overlap(&a, &b));
        assert!(!rects_overlap(&a, &c));
    }
}

// Tests build DOM via `headless::build_dom_tree` (the real HTML parser), which is
// native-feature-gated — so these are too, matching `layout.rs`/`css.rs`'s tests.
#[cfg(all(test, feature = "native"))]
mod dom_tests {
    use super::*;
    use crate::headless::build_dom_tree;

    fn doc_for(html: &str) -> Document {
        build_dom_tree(html, "http://test/")
    }

    #[test]
    fn effective_colors_walks_ancestors_for_inherited_and_painted_through_values() {
        let doc = doc_for(
            r#"<html><body style="background:#eeeeee; color: #111111;"><div><span id="x">hi</span></div></body></html>"#,
        );
        let sheet = crate::css::collect_stylesheet(&doc);
        let span_idx = doc.get_element_by_id("x").unwrap();
        let (fg, bg) = effective_colors(&doc, &sheet, span_idx);
        assert_eq!(fg, Color(0x11, 0x11, 0x11), "color inherits down from body");
        assert_eq!(
            bg,
            Color(0xee, 0xee, 0xee),
            "no bg on span/div — paints through to body's"
        );
    }

    #[test]
    fn effective_colors_default_to_black_on_white_with_no_css_at_all() {
        let doc = doc_for("<html><body><p id=\"x\">hi</p></body></html>");
        let sheet = crate::css::collect_stylesheet(&doc);
        let idx = doc.get_element_by_id("x").unwrap();
        let (fg, bg) = effective_colors(&doc, &sheet, idx);
        assert_eq!(fg, Color(0, 0, 0));
        assert_eq!(bg, Color(255, 255, 255));
    }

    #[test]
    fn focusable_elements_orders_positive_tabindex_before_zero_and_drops_negative() {
        let doc = doc_for(
            r#"<html><body>
                <button id="b1">one</button>
                <a href="/x" id="a1" tabindex="2">two</a>
                <input id="i1" tabindex="1">
                <button id="b2" tabindex="-1">skipped</button>
                <button id="b3" disabled>also skipped</button>
            </body></html>"#,
        );
        let order = focusable_elements(&doc);
        let ids: Vec<String> = order
            .iter()
            .map(|&idx| doc.elements[idx].id.clone().unwrap_or_default())
            .collect();
        // tabindex=1 before tabindex=2, both before the two tabindex=0/native stops (b1 then
        // document order among zeros); b2 (negative) and b3 (disabled) never appear.
        assert_eq!(ids, vec!["i1", "a1", "b1"]);
    }

    #[test]
    fn drive_tab_traversal_wraps_around_and_records_stops() {
        let doc = doc_for(
            r#"<html><body><button id="a">A</button><button id="b">B</button></body></html>"#,
        );
        let trace = drive_tab_traversal(&doc, &[], 5, TabDirection::Forward);
        assert_eq!(trace.stops.len(), 5);
        let ids: Vec<String> = trace
            .stops
            .iter()
            .map(|s| s.selector_hint.clone())
            .collect();
        assert_eq!(
            ids,
            vec!["#a", "#b", "#a", "#b", "#a"],
            "wraps around cyclically"
        );
        assert!(
            !trace.possible_trap,
            "no dialog ancestor at all — nothing to flag"
        );
    }

    #[test]
    fn drive_tab_traversal_flags_a_modal_that_never_lets_focus_out() {
        let doc = doc_for(
            r#"<html><body>
                <div role="dialog">
                    <button id="a">A</button>
                    <button id="b">B</button>
                </div>
            </body></html>"#,
        );
        // Every focusable element on the page is inside the dialog — the tab order can never
        // reach anything outside it, so this is a genuine, fully-static trap.
        let trace = drive_tab_traversal(&doc, &[], 6, TabDirection::Forward);
        assert!(trace.possible_trap);
        assert!(trace.trap_reason.is_some());
    }

    #[test]
    fn drive_tab_traversal_does_not_flag_a_modal_with_a_real_exit() {
        let doc = doc_for(
            r#"<html><body>
                <div role="dialog">
                    <button id="a">A</button>
                </div>
                <button id="exit">outside</button>
            </body></html>"#,
        );
        let trace = drive_tab_traversal(&doc, &[], 6, TabDirection::Forward);
        assert!(
            !trace.possible_trap,
            "tab order does reach a stop outside the dialog"
        );
    }

    #[test]
    fn check_role_resolves_first_valid_fallback_token() {
        let doc =
            doc_for(r#"<html><body><div id="x" role="not-a-role button">hi</div></body></html>"#);
        let idx = doc.get_element_by_id("x").unwrap();
        let rc = check_role(&doc, idx).unwrap();
        assert!(rc.valid);
        assert_eq!(rc.resolved.as_deref(), Some("button"));
    }

    #[test]
    fn check_role_flags_abstract_role_use_distinctly_from_garbage() {
        let doc = doc_for(r#"<html><body><div id="x" role="widget">hi</div></body></html>"#);
        let idx = doc.get_element_by_id("x").unwrap();
        let rc = check_role(&doc, idx).unwrap();
        assert!(!rc.valid);
        assert!(rc.used_abstract);

        let doc2 =
            doc_for(r#"<html><body><div id="y" role="totally-made-up">hi</div></body></html>"#);
        let idx2 = doc2.get_element_by_id("y").unwrap();
        let rc2 = check_role(&doc2, idx2).unwrap();
        assert!(!rc2.valid);
        assert!(!rc2.used_abstract);
    }

    #[test]
    fn check_role_none_when_no_role_attribute() {
        let doc = doc_for(r#"<html><body><div id="x">hi</div></body></html>"#);
        let idx = doc.get_element_by_id("x").unwrap();
        assert!(check_role(&doc, idx).is_none());
    }

    #[test]
    fn accessible_name_prefers_labelledby_over_everything_else() {
        let doc = doc_for(
            r#"<html><body>
                <span id="lbl">Real Name</span>
                <button id="x" aria-labelledby="lbl" aria-label="ignored" title="also ignored">text</button>
            </body></html>"#,
        );
        let idx = doc.get_element_by_id("x").unwrap();
        assert_eq!(accessible_name(&doc, idx), "Real Name");
    }

    #[test]
    fn accessible_name_falls_back_through_the_full_priority_chain() {
        let doc = doc_for(
            r#"<html><body><button id="x" aria-label="From aria-label">text</button></body></html>"#,
        );
        let idx = doc.get_element_by_id("x").unwrap();
        assert_eq!(accessible_name(&doc, idx), "From aria-label");

        let doc2 = doc_for(r#"<html><body><button id="x">Button Text</button></body></html>"#);
        let idx2 = doc2.get_element_by_id("x").unwrap();
        assert_eq!(accessible_name(&doc2, idx2), "Button Text");

        let doc3 = doc_for(r#"<html><body><img id="x" alt="An image" src="a.png"></body></html>"#);
        let idx3 = doc3.get_element_by_id("x").unwrap();
        assert_eq!(accessible_name(&doc3, idx3), "An image");

        let doc4 = doc_for(
            r#"<html><body><label for="x">Email</label><input id="x" type="text"></body></html>"#,
        );
        let idx4 = doc4.get_element_by_id("x").unwrap();
        assert_eq!(accessible_name(&doc4, idx4), "Email");

        let doc5 =
            doc_for(r#"<html><body><label>Phone <input id="x" type="text"></label></body></html>"#);
        let idx5 = doc5.get_element_by_id("x").unwrap();
        assert_eq!(accessible_name(&doc5, idx5), "Phone");

        let doc6 =
            doc_for(r#"<html><body><div id="x" title="Fallback title"></div></body></html>"#);
        let idx6 = doc6.get_element_by_id("x").unwrap();
        assert_eq!(accessible_name(&doc6, idx6), "Fallback title");
    }

    #[test]
    fn accessible_name_empty_when_nothing_resolves() {
        let doc = doc_for(r#"<html><body><div id="x"></div></body></html>"#);
        let idx = doc.get_element_by_id("x").unwrap();
        assert_eq!(accessible_name(&doc, idx), "");
    }

    #[test]
    fn element_rect_and_geometry_integration() {
        let html = "<html><body><button id=\"go\" style=\"width:80px;height:20px\">Go</button></body></html>";
        let doc = doc_for(html);
        let (_, rects) = layout::layout_page_with_geometry(&doc, 800, 600);
        let idx = doc.get_element_by_id("go").unwrap();
        let rect = element_rect(&rects, idx).expect("button should have a rect");
        assert!(rect.w > 0 && rect.h > 0);
    }
}
