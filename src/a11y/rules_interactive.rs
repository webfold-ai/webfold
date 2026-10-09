//! Interaction and ARIA rules: 2.1.1, 2.1.2, 2.4.1, 2.4.3, 4.1.2.

use super::finding::{A11yFinding, AuditCx, Confidence, Level, Severity};
use super::{
    check_role, drive_tab_traversal, focusable_elements, is_focusable, nearest_dialog_ancestor,
    tab_index, TabDirection,
};

use Confidence::{Advisory, Deterministic};

fn in_scope(cx: &AuditCx<'_>, el: usize) -> bool {
    cx.is_rendered(el) && !cx.is_aria_hidden(el)
}

fn explicit_role(cx: &AuditCx<'_>, el: usize) -> Option<String> {
    cx.attr(el, "role")
        .and_then(|r| r.split_whitespace().next())
        .map(|r| r.to_ascii_lowercase())
}

// ── 2.1.1 Keyboard ──────────────────────────────────────────────────────────────────────

const KEYBOARD: (&str, &str, Level) = ("keyboard", "2.1.1", Level::A);

const WIDGET_ROLES: &[&str] = &[
    "button",
    "link",
    "checkbox",
    "radio",
    "switch",
    "tab",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "slider",
    "spinbutton",
    "textbox",
    "combobox",
    "searchbox",
];

/// Roles whose items are legitimately reached through a container's `aria-activedescendant`.
const ACTIVEDESCENDANT_ITEMS: &[&str] = &["option", "treeitem", "gridcell", "row", "cell"];

fn contains_focusable(cx: &AuditCx<'_>, el: usize) -> bool {
    let mut found = false;
    cx.doc.walk_children(el, &mut |i, _| {
        if is_focusable(cx.doc, i) {
            found = true;
        }
    });
    found
}

/// SC 2.1.1: (a) elements given an interactive ARIA role on a non-native element but no
/// `tabindex` cannot be reached with Tab (deterministic); (b) elements with a mouse-only inline
/// handler (`onclick`, `onmousedown`, ...) that are not focusable, have no key handler and
/// contain no focusable control (advisory: a script may add keyboard support, or a sibling
/// control may offer the same function).
pub fn keyboard(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    let mut out = Vec::new();
    for &el in cx.elements() {
        if !in_scope(cx, el) || cx.is_disabled(el) {
            continue;
        }
        let tag = cx.tag(el);
        let native_focusable = super::is_natively_focusable(cx.doc, el);
        let role = explicit_role(cx, el);
        if let Some(r) = role.as_deref() {
            if WIDGET_ROLES.contains(&r)
                && !native_focusable
                && !cx.has_attr(el, "tabindex")
                && !ACTIVEDESCENDANT_ITEMS.contains(&r)
            {
                out.push(cx.finding(
                    KEYBOARD,
                    Severity::Serious,
                    Deterministic,
                    Some(el),
                    format!("Element with role=\"{r}\" is not keyboard focusable"),
                    format!("tag={tag} role={r} tabindex=<absent>"),
                ));
                continue;
            }
        }
        let mouse_only = ["onclick", "onmousedown", "onmouseup", "ondblclick"]
            .iter()
            .any(|h| cx.has_attr(el, h));
        let key_handler = ["onkeydown", "onkeyup", "onkeypress"]
            .iter()
            .any(|h| cx.has_attr(el, h));
        if mouse_only
            && !key_handler
            && !is_focusable(cx.doc, el)
            && !matches!(tag.as_str(), "body" | "html")
            && !contains_focusable(cx, el)
        {
            out.push(cx.finding(
                KEYBOARD,
                Severity::Serious,
                Advisory,
                Some(el),
                "Mouse-only event handler on an element that cannot receive keyboard focus",
                format!("tag={tag} handler=onclick-family tabindex=<absent>"),
            ));
        }
    }
    out
}

// ── 2.1.2 No Keyboard Trap ──────────────────────────────────────────────────────────────

const NO_TRAP: (&str, &str, Level) = ("no-keyboard-trap", "2.1.2", Level::A);

/// SC 2.1.2 (advisory): the static tab order never leaves a `role=dialog`/`<dialog>` region it
/// starts in because nothing else is focusable. A script may close the dialog on Escape, which
/// this static check cannot see, so it is never reported as deterministic.
pub fn no_keyboard_trap(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    let order: Vec<usize> = focusable_elements(cx.doc)
        .into_iter()
        .filter(|&e| in_scope(cx, e))
        .collect();
    if order.is_empty() {
        return Vec::new();
    }
    let trace = drive_tab_traversal(cx.doc, &[], order.len() * 2 + 1, TabDirection::Forward);
    if !trace.possible_trap {
        return Vec::new();
    }
    let dialog = trace
        .stops
        .first()
        .and_then(|s| nearest_dialog_ancestor(cx.doc, s.el_idx));
    vec![cx.finding(
        NO_TRAP,
        Severity::Serious,
        Advisory,
        dialog,
        "Tab order never leaves the dialog region",
        trace.trap_reason.unwrap_or_default(),
    )]
}

// ── 2.4.3 Focus Order ───────────────────────────────────────────────────────────────────

const FOCUS_ORDER: (&str, &str, Level) = ("focus-order", "2.4.3", Level::A);

/// SC 2.4.3 (advisory): positive `tabindex` values override document order and almost always
/// produce an order that diverges from the reading order.
pub fn focus_order(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    let mut out = Vec::new();
    for &el in cx.elements() {
        if !in_scope(cx, el) {
            continue;
        }
        if let Some(t) = tab_index(cx.doc, el).filter(|t| *t > 0) {
            out.push(cx.finding(
                FOCUS_ORDER,
                Severity::Moderate,
                Advisory,
                Some(el),
                "Positive tabindex overrides the natural focus order",
                format!("tabindex={t}"),
            ));
        }
    }
    out
}

// ── 2.4.1 Bypass Blocks ─────────────────────────────────────────────────────────────────

const BYPASS: (&str, &str, Level) = ("bypass-blocks", "2.4.1", Level::A);

/// SC 2.4.1: a skip link, a `main` landmark, or headings give a bypass mechanism. A skip link
/// among the first three focusable elements that targets a missing id is deterministic. A page
/// with navigation or at least three focusable elements and none of the mechanisms is advisory
/// (whether blocks repeat across pages is unknowable from one document).
pub fn bypass_blocks(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    let focusables: Vec<usize> = focusable_elements(cx.doc)
        .into_iter()
        .filter(|&e| in_scope(cx, e))
        .collect();
    let mut out = Vec::new();
    let mut has_skip = false;
    for &el in focusables.iter().take(3) {
        if cx.tag(el) != "a" {
            continue;
        }
        let Some(href) = cx.attr(el, "href").map(str::trim) else {
            continue;
        };
        let Some(frag) = href.strip_prefix('#') else {
            continue;
        };
        if frag.is_empty() || frag == "top" {
            continue;
        }
        let target = cx.doc.get_element_by_id(frag).or_else(|| {
            cx.doc
                .get_elements_by_tag_name("a")
                .into_iter()
                .find(|&a| cx.attr(a, "name") == Some(frag))
        });
        if target.is_some() {
            has_skip = true;
        } else {
            out.push(cx.finding(
                BYPASS,
                Severity::Serious,
                Deterministic,
                Some(el),
                "Skip link targets an id that does not exist",
                format!("href={href}"),
            ));
        }
    }
    let has_main = cx.elements().iter().any(|&e| {
        in_scope(cx, e) && (cx.tag(e) == "main" || explicit_role(cx, e).as_deref() == Some("main"))
    });
    let has_heading = cx.elements().iter().any(|&e| {
        in_scope(cx, e)
            && (matches!(cx.tag(e).as_str(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
                || explicit_role(cx, e).as_deref() == Some("heading"))
    });
    let has_nav = cx.elements().iter().any(|&e| {
        in_scope(cx, e)
            && (cx.tag(e) == "nav" || explicit_role(cx, e).as_deref() == Some("navigation"))
    });
    if !has_skip && !has_main && !has_heading && (has_nav || focusables.len() >= 3) {
        out.push(cx.finding(
            BYPASS,
            Severity::Moderate,
            Advisory,
            cx.doc.document_element,
            "No skip link, main landmark or headings provide a way to bypass repeated blocks",
            format!("focusable={} nav={has_nav}", focusables.len()),
        ));
    }
    out
}

// ── 4.1.2 Name, Role, Value ─────────────────────────────────────────────────────────────

const NRV: (&str, &str, Level) = ("name-role-value", "4.1.2", Level::A);

const NAME_REQUIRED: &[&str] = &[
    "button",
    "checkbox",
    "combobox",
    "listbox",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "option",
    "radio",
    "searchbox",
    "slider",
    "spinbutton",
    "switch",
    "tab",
    "textbox",
    "treeitem",
    "progressbar",
    "meter",
    "dialog",
    "alertdialog",
    "tree",
    "grid",
    "treegrid",
    "tablist",
    "menu",
    "menubar",
    "toolbar",
];

const VALID_ARIA_ATTRS: &[&str] = &[
    "aria-activedescendant",
    "aria-atomic",
    "aria-autocomplete",
    "aria-braillelabel",
    "aria-brailleroledescription",
    "aria-busy",
    "aria-checked",
    "aria-colcount",
    "aria-colindex",
    "aria-colindextext",
    "aria-colspan",
    "aria-controls",
    "aria-current",
    "aria-describedby",
    "aria-description",
    "aria-details",
    "aria-disabled",
    "aria-dropeffect",
    "aria-errormessage",
    "aria-expanded",
    "aria-flowto",
    "aria-grabbed",
    "aria-haspopup",
    "aria-hidden",
    "aria-invalid",
    "aria-keyshortcuts",
    "aria-label",
    "aria-labelledby",
    "aria-level",
    "aria-live",
    "aria-modal",
    "aria-multiline",
    "aria-multiselectable",
    "aria-orientation",
    "aria-owns",
    "aria-placeholder",
    "aria-posinset",
    "aria-pressed",
    "aria-readonly",
    "aria-relevant",
    "aria-required",
    "aria-roledescription",
    "aria-rowcount",
    "aria-rowindex",
    "aria-rowindextext",
    "aria-rowspan",
    "aria-selected",
    "aria-setsize",
    "aria-sort",
    "aria-valuemax",
    "aria-valuemin",
    "aria-valuenow",
    "aria-valuetext",
];

/// (role, required attribute) for roles used on non-native elements.
const REQUIRED_ATTRS: &[(&str, &str)] = &[
    ("checkbox", "aria-checked"),
    ("switch", "aria-checked"),
    ("radio", "aria-checked"),
    ("menuitemcheckbox", "aria-checked"),
    ("menuitemradio", "aria-checked"),
    ("slider", "aria-valuenow"),
    ("scrollbar", "aria-valuenow"),
    ("heading", "aria-level"),
    ("combobox", "aria-expanded"),
];

/// (role, allowed parent roles) for explicit roles that need a context.
const REQUIRED_CONTEXT: &[(&str, &[&str])] = &[
    ("tab", &["tablist"]),
    ("option", &["listbox", "combobox"]),
    ("menuitem", &["menu", "menubar", "group"]),
    ("menuitemcheckbox", &["menu", "menubar", "group"]),
    ("menuitemradio", &["menu", "menubar", "group"]),
    ("treeitem", &["tree", "group"]),
    ("listitem", &["list", "group"]),
    ("row", &["table", "grid", "treegrid", "rowgroup"]),
    ("cell", &["row"]),
    ("gridcell", &["row"]),
    ("columnheader", &["row"]),
    ("rowheader", &["row"]),
];

/// Boolean-ish ARIA attributes and their allowed values.
const ENUM_ATTRS: &[(&str, &[&str])] = &[
    ("aria-hidden", &["true", "false", "undefined"]),
    ("aria-disabled", &["true", "false"]),
    ("aria-required", &["true", "false"]),
    ("aria-readonly", &["true", "false"]),
    ("aria-multiselectable", &["true", "false"]),
    ("aria-modal", &["true", "false"]),
    ("aria-busy", &["true", "false"]),
    ("aria-expanded", &["true", "false", "undefined"]),
    ("aria-selected", &["true", "false", "undefined"]),
    ("aria-checked", &["true", "false", "mixed", "undefined"]),
    ("aria-pressed", &["true", "false", "mixed", "undefined"]),
];

const IDREF_ATTRS: &[&str] = &[
    "aria-labelledby",
    "aria-describedby",
    "aria-activedescendant",
    "aria-owns",
    "aria-details",
    "aria-errormessage",
    "aria-controls",
    "aria-flowto",
];

fn role_ancestors(cx: &AuditCx<'_>, el: usize) -> Vec<String> {
    let mut v = Vec::new();
    let mut cur = cx.parent(el);
    while let Some(p) = cur {
        v.push(cx.role(p));
        cur = cx.parent(p);
    }
    v
}

fn is_native_widget(cx: &AuditCx<'_>, el: usize) -> bool {
    matches!(
        cx.tag(el).as_str(),
        "input"
            | "button"
            | "select"
            | "textarea"
            | "a"
            | "summary"
            | "option"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
    )
}

/// SC 4.1.2: valid roles, required accessible names (links are reported by 2.4.4 and images by
/// 1.1.1), required ARIA attributes and context, valid ARIA attribute names and values,
/// resolvable id references, no `aria-hidden` on focusable content, no presentational role on
/// focusable elements, no nested interactive controls, and titled frames. All deterministic
/// except nested-interactive detection, which is advisory.
pub fn name_role_value(cx: &AuditCx<'_>) -> Vec<A11yFinding> {
    let mut out = Vec::new();
    for &el in cx.elements() {
        if !cx.is_rendered(el) {
            continue;
        }
        let tag = cx.tag(el);
        let aria_hidden = cx.is_aria_hidden(el);
        // Role validity.
        if let Some(rc) = check_role(cx.doc, el) {
            if !rc.valid {
                out.push(cx.finding(
                    NRV,
                    Severity::Serious,
                    Deterministic,
                    Some(el),
                    if rc.used_abstract {
                        "Abstract ARIA role must not be used"
                    } else {
                        "Invalid ARIA role"
                    },
                    format!("role={}", rc.raw),
                ));
            }
        }
        // ARIA attribute validity (applies even when hidden: the markup is still wrong).
        if let Some(e) = cx.doc.elements.get(el) {
            for (k, v) in e.attributes.iter() {
                let key = k.to_ascii_lowercase();
                if !key.starts_with("aria-") {
                    continue;
                }
                if !VALID_ARIA_ATTRS.contains(&key.as_str()) {
                    out.push(cx.finding(
                        NRV,
                        Severity::Serious,
                        Deterministic,
                        Some(el),
                        "Unknown ARIA attribute",
                        format!("attribute={key}"),
                    ));
                    continue;
                }
                if let Some((_, allowed)) = ENUM_ATTRS.iter().find(|(n, _)| *n == key) {
                    let val = v.trim().to_ascii_lowercase();
                    if !allowed.contains(&val.as_str()) {
                        out.push(cx.finding(
                            NRV,
                            Severity::Moderate,
                            Deterministic,
                            Some(el),
                            "ARIA attribute has an invalid value",
                            format!("{key}={v} allowed={}", allowed.join("|")),
                        ));
                    }
                }
                if IDREF_ATTRS.contains(&key.as_str()) {
                    let ids: Vec<&str> = v.split_whitespace().collect();
                    let missing: Vec<&str> = ids
                        .iter()
                        .copied()
                        .filter(|id| cx.doc.get_element_by_id(id).is_none())
                        .collect();
                    let expanded_false = key == "aria-controls"
                        && cx
                            .attr_lower(el, "aria-expanded")
                            .is_some_and(|x| x == "false");
                    let all_missing = !ids.is_empty() && missing.len() == ids.len();
                    let relevant = if key == "aria-labelledby" || key == "aria-describedby" {
                        all_missing
                    } else {
                        !missing.is_empty()
                    };
                    if relevant && !expanded_false {
                        out.push(cx.finding(
                            NRV,
                            Severity::Serious,
                            Deterministic,
                            Some(el),
                            "ARIA attribute references an id that does not exist",
                            format!("{key}={v} missing={}", missing.join(" ")),
                        ));
                    }
                }
            }
        }
        // aria-hidden on focusable content.
        if cx
            .attr_lower(el, "aria-hidden")
            .is_some_and(|v| v == "true")
            && (is_focusable(cx.doc, el)
                || super::tab_index(cx.doc, el).is_some_and(|t| t >= 0)
                || {
                    let mut f = false;
                    cx.doc
                        .walk_children(el, &mut |i, _| f |= is_focusable(cx.doc, i));
                    f
                })
        {
            out.push(cx.finding(
                NRV,
                Severity::Serious,
                Deterministic,
                Some(el),
                "aria-hidden=\"true\" element is, or contains, focusable content",
                "aria-hidden=true with focusable element",
            ));
        }
        if aria_hidden {
            continue;
        }
        let role = cx.role(el);
        let explicit = explicit_role(cx, el);
        // Presentational role on a focusable element.
        if matches!(explicit.as_deref(), Some("presentation" | "none")) && is_focusable(cx.doc, el)
        {
            out.push(cx.finding(
                NRV,
                Severity::Serious,
                Deterministic,
                Some(el),
                "Presentational role on a focusable element is ignored by browsers",
                format!("role={} tag={tag}", explicit.clone().unwrap_or_default()),
            ));
        }
        // Frames.
        if matches!(tag.as_str(), "iframe" | "frame") && cx.name(el).is_empty() {
            out.push(cx.finding(
                NRV,
                Severity::Serious,
                Deterministic,
                Some(el),
                "Frame has no title",
                "title/aria-label/aria-labelledby absent",
            ));
        }
        // Required accessible name.
        let img_like = role == "img" || role == "link";
        if NAME_REQUIRED.contains(&role.as_str()) && !img_like && cx.name(el).is_empty() {
            let widget = matches!(
                role.as_str(),
                "button"
                    | "checkbox"
                    | "radio"
                    | "switch"
                    | "textbox"
                    | "searchbox"
                    | "combobox"
                    | "listbox"
                    | "slider"
                    | "spinbutton"
                    | "menuitem"
                    | "tab"
            );
            // Native input/select/textarea with no label: 3.3.2 context, same 4.1.2 failure.
            out.push(cx.finding(
                NRV,
                if widget {
                    Severity::Critical
                } else {
                    Severity::Serious
                },
                Deterministic,
                Some(el),
                format!("Element with role \"{role}\" has no accessible name"),
                format!("tag={tag} role={role} name=<empty>"),
            ));
        }
        // Required ARIA attributes on non-native widgets.
        if let Some(r) = explicit.as_deref() {
            if !is_native_widget(cx, el) || r == "heading" && !tag.starts_with('h') {
                for (rr, attr) in REQUIRED_ATTRS {
                    if *rr == r && !cx.has_attr(el, attr) && !(r == "combobox" && tag == "select") {
                        out.push(cx.finding(
                            NRV,
                            Severity::Serious,
                            Deterministic,
                            Some(el),
                            format!("role=\"{r}\" requires the {attr} attribute"),
                            format!("role={r} missing={attr}"),
                        ));
                    }
                }
            }
            if let Some((_, parents)) = REQUIRED_CONTEXT.iter().find(|(n, _)| *n == r) {
                let ancestors = role_ancestors(cx, el);
                if !ancestors.iter().any(|a| parents.contains(&a.as_str())) {
                    out.push(cx.finding(
                        NRV,
                        Severity::Serious,
                        Deterministic,
                        Some(el),
                        format!("role=\"{r}\" is not inside a required parent role"),
                        format!("required_parent={}", parents.join("|")),
                    ));
                }
            }
        }
        // Nested interactive controls.
        if matches!(role.as_str(), "button" | "link") && is_focusable(cx.doc, el) {
            let mut nested = None;
            cx.doc.walk_children(el, &mut |i, _| {
                if nested.is_none()
                    && is_focusable(cx.doc, i)
                    && matches!(
                        cx.role(i).as_str(),
                        "button" | "link" | "checkbox" | "textbox"
                    )
                {
                    nested = Some(i);
                }
            });
            if let Some(n) = nested {
                out.push(cx.finding(
                    NRV,
                    Severity::Serious,
                    Advisory,
                    Some(el),
                    "Interactive control nested inside another interactive control",
                    format!("nested={}", cx.selector(n)),
                ));
            }
        }
    }
    out
}
