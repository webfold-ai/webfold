//! `aria-roledescription`: the attribute may only be used on an element whose role supports it.
//!
//! The role description is a custom name for the role ("table of contents" for a `navigation`),
//! and only a few roles are allowed to carry one. The list of roles that support the attribute
//! is axe's own list — the `supportedRoles` option of axe's `aria-roledescription` check —
//! carried here as data, not as code.
//!
//! Facts the rule reads: the presence of the `aria-roledescription` attribute, and the element's
//! role (its explicit `role` attribute, else its implicit HTML role, with ARIA's conflict
//! resolution applied). Both are in the parsed document.
//!
//! The rule answers in three ways, as axe does: a role that supports the attribute passes; an
//! element whose role is neither `presentation` nor `none` is a **review**, because whether the
//! role description is announced depends on the screen reader; an element with no role at all,
//! or with a presentational role, fails.

use super::roles;
use super::support::{elements, global_aria_attr, node, role_attr, screen_hidden, Names, Tally};
use crate::a11y::is_focusable;
use crate::dom::Document;
use crate::lighthouse::axe::{AxeCx, Outcome};

/// The roles that may carry an `aria-roledescription` (axe's `supportedRoles`).
const SUPPORTED_ROLES: &[&str] = &[
    "button",
    "img",
    "image",
    "checkbox",
    "radio",
    "combobox",
    "menuitemcheckbox",
    "menuitemradio",
];

/// `aria-roledescription`: the attribute needs a role that supports it.
pub(crate) fn roledescription(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        if e.attr("aria-roledescription").is_none() {
            continue;
        }
        if screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        match role_of_element(cx.doc, el) {
            Some(role) if SUPPORTED_ROLES.contains(&role) => {}
            Some(role) if role == "presentation" || role == "none" => t.fail(node(
                cx.doc,
                el,
                format!(
                    "The role \"{role}\" does not support aria-roledescription; give the element a \
                     role that does."
                ),
            )),
            Some(role) => t.review(node(
                cx.doc,
                el,
                format!(
                    "The role \"{role}\" does not support aria-roledescription; check that the role \
                     description is announced by supported screen readers."
                ),
            )),
            None => t.fail(node(
                cx.doc,
                el,
                "The element has no role, so it cannot carry an aria-roledescription; give the \
                 element a role that supports it.",
            )),
        }
    }
    t.finish()
}

/// The element's role: its explicit `role` when it has a usable one, else its implicit HTML
/// role. A presentational role (`none`, `presentation`) gives way to the implicit role when
/// the element carries a global `aria-*` attribute or can be focused — ARIA's conflict
/// resolution, which axe applies before it reads the role.
fn role_of_element(doc: &Document, el: usize) -> Option<&'static str> {
    let e = doc.elements.get(el)?;
    let explicit = role_attr(e).and_then(roles::resolve_role_attr);
    match explicit {
        Some(role) if role == "none" || role == "presentation" => {
            if global_aria_attr(e).is_some() || is_focusable(doc, el) {
                roles::native_role(e).filter(|r| *r != "generic")
            } else {
                Some(role)
            }
        }
        Some(role) => Some(role),
        None => roles::native_role(e).filter(|r| *r != "generic"),
    }
}
