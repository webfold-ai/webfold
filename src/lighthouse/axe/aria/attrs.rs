//! Rules about an element's `aria-*` states and properties: which exist, which the role supports,
//! which values are valid, which the role requires, which it prohibits, and the conditional ones.

use super::roles::{self, ValueKind};
use super::support::{
    ancestors, aria_attr_names, attr_nonblank, elements, has_aria_attr, id_map, meaningful_role,
    node, role_of, screen_hidden, tag, value_ok, Names, Tally,
};
use crate::a11y::is_focusable;
use crate::lighthouse::axe::{AxeCx, Outcome};

/// `aria-valid-attr`: every `aria-*` attribute must be one ARIA 1.2 defines.
pub(crate) fn valid_attr(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        if !has_aria_attr(e) || screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        for name in aria_attr_names(e) {
            if roles::attr_spec(&name).is_none() {
                t.fail(node(
                    cx.doc,
                    el,
                    format!("{name} is not an ARIA attribute."),
                ));
            }
        }
    }
    t.finish()
}

/// `aria-valid-attr-value`: each known `aria-*` attribute must carry a value of its type, and an
/// id reference must name an element that exists.
pub(crate) fn valid_attr_value(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let ids = id_map(cx.doc);
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        if !has_aria_attr(e) || screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        // aria-controls may name an element that is not in the DOM yet while the control is
        // collapsed (the popup is created on expand), so a collapsed control is not checked.
        let collapsed = e.attr("aria-expanded").map(str::trim) == Some("false");
        for name in aria_attr_names(e) {
            let Some(spec) = roles::attr_spec(&name) else {
                continue;
            };
            if name == "aria-controls" && collapsed {
                continue;
            }
            let raw = e.attr(&name).unwrap_or("");
            if !value_ok(&ids, spec.kind, spec.empty_ok, raw) {
                t.fail(node(
                    cx.doc,
                    el,
                    format!(
                        "The value \"{raw}\" is not valid for {name}: {}.",
                        describe_kind(spec.kind)
                    ),
                ));
            }
        }
    }
    t.finish()
}

fn describe_kind(kind: ValueKind) -> &'static str {
    match kind {
        ValueKind::Boolean => "use true or false",
        ValueKind::Token(_) => "use one of the listed tokens",
        ValueKind::Tokens(_) => "use one or more of the listed tokens",
        ValueKind::IdRef => "the id must exist in the document",
        ValueKind::IdRefs => "at least one listed id must exist in the document",
        ValueKind::Int(_) => "use an integer within the allowed range",
        ValueKind::Decimal => "use a number",
        ValueKind::Text => "any text",
    }
}

/// `aria-allowed-attr`: a known `aria-*` attribute must be one the element's role supports.
pub(crate) fn allowed_attr(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        if !has_aria_attr(e) || screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        let role = role_of(cx.doc, el);
        let allowed = roles::allowed_attrs(role);
        let invalid: Vec<String> = aria_attr_names(e)
            .into_iter()
            .filter(|n| roles::attr_spec(n).is_some())
            .filter(|n| !allowed.contains(&n.as_str()))
            .filter(|n| !ignored_attr(e, n))
            .collect();
        if invalid.is_empty() {
            continue;
        }
        if role.is_none() && !e.is_html() && !is_focusable(cx.doc, el) {
            t.review(node(
                cx.doc,
                el,
                format!("{} is not an ARIA attribute this element's role is known to support; the element has no role to check against.", invalid.join(", ")),
            ));
            continue;
        }
        let who = role.map_or_else(
            || "an element with no role".to_string(),
            |r| format!("role \"{r}\""),
        );
        t.fail(node(
            cx.doc,
            el,
            format!("{} is not supported on {who}.", invalid.join(", ")),
        ));
    }
    t.finish()
}

/// `aria-required="false"` and `aria-multiline="false"` on a contenteditable are harmless.
fn ignored_attr(e: &crate::dom::Element, name: &str) -> bool {
    match name {
        "aria-required" => e.attr(name).map(str::trim) == Some("false"),
        "aria-multiline" => {
            e.attr(name).map(str::trim) == Some("false") && e.attr("contenteditable").is_some()
        }
        _ => false,
    }
}

/// `aria-required-attr`: an explicit role must carry the states and properties it requires, unless
/// the native element supplies them.
pub(crate) fn required_attr(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        if e.attr("role").is_none() || screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        let Some(role) = e.attr("role").and_then(roles::resolve_role_attr) else {
            continue;
        };
        let Some(spec) = roles::role_spec(role) else {
            continue;
        };
        if spec.required.is_empty() {
            continue;
        }
        // A static separator needs no value; a closed combobox needs no list; a slider with
        // valuetext is described by it.
        if role == "separator" && !is_focusable(cx.doc, el) {
            continue;
        }
        if role == "combobox" && e.attr("aria-expanded").map(str::trim) == Some("false") {
            continue;
        }
        if role == "slider" && attr_nonblank(e, "aria-valuetext").is_some() {
            continue;
        }
        let missing: Vec<&str> = spec
            .required
            .iter()
            .copied()
            .filter(|a| {
                !e.attr(a).is_some_and(|v| !v.is_empty()) && !implicit_attr(&tag(cx.doc, el), e, a)
            })
            .collect();
        if !missing.is_empty() {
            t.fail(node(
                cx.doc,
                el,
                format!(
                    "Element with role \"{role}\" is missing required {}.",
                    missing.join(", ")
                ),
            ));
        }
    }
    t.finish()
}

/// States the native element supplies without an attribute (HTML-AAM implicit values).
fn implicit_attr(tag: &str, e: &crate::dom::Element, attr: &str) -> bool {
    match attr {
        "aria-level" => matches!(tag, "h1" | "h2" | "h3" | "h4" | "h5" | "h6"),
        "aria-checked" => {
            tag == "input"
                && e.attr("type")
                    .is_some_and(|t| t.eq_ignore_ascii_case("checkbox"))
        }
        "aria-valuenow" => {
            tag == "input"
                && e.attr("type")
                    .is_some_and(|t| t.eq_ignore_ascii_case("range"))
        }
        _ => false,
    }
}

/// `aria-prohibited-attr`: a role that prohibits naming must not carry `aria-label` or
/// `aria-labelledby`. Text in the element makes the finding a review, not a failure.
pub(crate) fn prohibited_attr(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        if !has_aria_attr(e) || screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        let role = role_of(cx.doc, el);
        let prohibited: &[&str] = match role {
            Some(r) => roles::role_spec(r).map_or(&[], |s| s.prohibited),
            None if ancestor_is_widget(cx.doc, el) => &[],
            None if naming_prohibited(cx.doc, el) => &["aria-label", "aria-labelledby"],
            // A roleless element HTML can name is not prohibited from naming itself. axe passes
            // `<object aria-label=".">` and `<area>`-style roleless naming for every element its
            // `standards/htmlElms` can name; the port failed all of them.
            None => &[],
        };
        let present: Vec<&str> = prohibited
            .iter()
            .copied()
            .filter(|a| e.attr(a).is_some_and(|v| !v.trim().is_empty()))
            .collect();
        if present.is_empty() {
            continue;
        }
        let text = cx.doc.inner_text(el);
        let msg = match role {
            Some(r) => format!("{} is prohibited on role \"{r}\".", present.join(", ")),
            None => format!(
                "{} is prohibited on an element with no role.",
                present.join(", ")
            ),
        };
        if !text.trim().is_empty() {
            t.review(node(
                cx.doc,
                el,
                format!("{msg} The element has text, so check whether the name is needed."),
            ));
        } else {
            t.fail(node(cx.doc, el, msg));
        }
    }
    t.finish()
}

/// Is the nearest role-bearing ancestor a widget?
fn ancestor_is_widget(doc: &crate::dom::Document, el: usize) -> bool {
    ancestors(doc, el)
        .into_iter()
        .find_map(|a| meaningful_role(doc, a))
        .and_then(roles::role_spec)
        .is_some_and(|s| s.kind == "widget")
}

/// The tags whose specification forbids an author-provided name: axe-core 4.14.0's
/// `standards/html-elms.js` marks exactly these `namingProhibited: true`. A name on one of them is
/// ignored by the accessible-name computation, so putting one there is the violation.
const NAMING_PROHIBITED: &[&str] = &[
    "a",
    "abbr",
    "area",
    "b",
    "bdi",
    "bdo",
    "body",
    "caption",
    "cite",
    "code",
    "data",
    "dd",
    "del",
    "div",
    "em",
    "figcaption",
    "i",
    "ins",
    "kbd",
    "label",
    "legend",
    "mark",
    "p",
    "pre",
    "q",
    "rp",
    "rt",
    "s",
    "samp",
    "small",
    "span",
    "strong",
    "sub",
    "sup",
    "time",
    "u",
    "var",
];

/// Whether naming this roleless element is prohibited: axe's `listProhibitedAttrs` for an element
/// with no role. It prohibits `aria-label`/`aria-labelledby` on a tag whose spec forbids naming,
/// and on a tag nothing knows at all — but not on a tag HTML can name (`object`, `embed`), and not
/// on a valid custom element name (`isValidCustomElementName`: lower-case with a dash).
fn naming_prohibited(doc: &crate::dom::Document, el: usize) -> bool {
    let Some(e) = doc.elements.get(el) else {
        return false;
    };
    let tag = tag(doc, el);
    if NAMING_PROHIBITED.contains(&tag.as_str()) {
        return true;
    }
    if tag.contains('-') {
        return false; // a custom element: axe allows reflected aria attributes on it
    }
    // Nothing in HTML-AAM or ARIA-in-HTML knows this tag, so the only name it could take is the
    // prohibited one.
    roles::native_role(e).is_none() && roles::html_allowed_roles(e).is_none()
}

/// `aria-conditional-attr`: `aria-checked` on a native checkbox must match its checked state, and
/// row-only attributes must sit on a treegrid row.
pub(crate) fn conditional_attr(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        if !has_aria_attr(e) || screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        if tag(cx.doc, el) == "input"
            && e.attr("type")
                .is_some_and(|ty| ty.eq_ignore_ascii_case("checkbox"))
        {
            if let Some(raw) = e.attr("aria-checked") {
                let lowered = raw.trim().to_ascii_lowercase();
                let want = if lowered == "mixed" || lowered == "true" {
                    lowered
                } else {
                    "false".to_string()
                };
                let have = if e.attr("checked").is_some() {
                    "true"
                } else {
                    "false"
                };
                if want != have {
                    t.fail(node(
                        cx.doc,
                        el,
                        format!("Remove aria-checked, or set it to \"{have}\" to match the checkbox state."),
                    ));
                }
            }
        }
        if role_of(cx.doc, el) == Some("row") {
            let invalid: Vec<&str> = [
                "aria-posinset",
                "aria-setsize",
                "aria-expanded",
                "aria-level",
            ]
            .into_iter()
            .filter(|a| e.attr(a).is_some())
            .collect();
            if invalid.is_empty() {
                continue;
            }
            if let Some(owner) = row_owner_role(cx.doc, el) {
                if owner != "treegrid" {
                    t.fail(node(
                        cx.doc,
                        el,
                        format!(
                            "{} is supported on treegrid rows only, not on a {owner} row.",
                            invalid.join(", ")
                        ),
                    ));
                }
            }
        }
    }
    t.finish()
}

/// The role of the nearest table-like ancestor of a row: `table` for a `table` without a role,
/// else the first of `treegrid`, `table` or `grid` in its `role`. `None` when there is none.
fn row_owner_role(doc: &crate::dom::Document, el: usize) -> Option<&'static str> {
    for a in ancestors(doc, el) {
        let Some(e) = doc.elements.get(a) else {
            continue;
        };
        match e.attr("role") {
            None if e.tag_name.eq_ignore_ascii_case("table") => return Some("table"),
            Some(raw) => {
                for tok in raw.split_whitespace() {
                    match tok {
                        "treegrid" => return Some("treegrid"),
                        "table" => return Some("table"),
                        "grid" => return Some("grid"),
                        _ => {}
                    }
                }
            }
            None => {}
        }
    }
    None
}
