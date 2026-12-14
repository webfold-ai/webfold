//! Rules about roles in relation to other elements: the role itself is valid, deprecated or
//! allowed on the element, and the role's required children and parent are present.

use super::roles::{self, native_role, RoleSpec};
use super::support::{
    ancestors, element_children, elements, global_aria_attr, id_map, meaningful_role, node,
    node_related, role_attr, screen_hidden, tag, Names, Tally,
};
use crate::a11y::is_focusable;
use crate::dom::Document;
use crate::lighthouse::axe::{AxeCx, Outcome};

/// Roles whose empty owned children are a review rather than a failure (axe's `reviewEmpty`).
const REVIEW_EMPTY: &[&str] = &[
    "doc-bibliography",
    "doc-endnotes",
    "grid",
    "list",
    "listbox",
    "menu",
    "menubar",
    "table",
    "tablist",
    "tree",
    "treegrid",
    "rowgroup",
];

/// `aria-roles`: a `role` attribute must name at least one role ARIA 1.2 defines and an author
/// may use.
pub(crate) fn roles_valid(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(raw) = cx.doc.elements.get(el).and_then(role_attr) else {
            continue;
        };
        if raw.trim().is_empty() || screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        if roles::resolve_role_attr(raw).is_some() {
            continue;
        }
        let abstract_used = raw
            .split_whitespace()
            .any(|tok| roles::role_spec(tok).is_some());
        let why = if abstract_used {
            "uses an abstract role, which authors may not use"
        } else {
            "names no ARIA role"
        };
        t.fail(node(cx.doc, el, format!("role=\"{raw}\" {why}.")));
    }
    t.finish()
}

/// `aria-deprecated-role`: a role ARIA 1.2 deprecates (`directory`, the `doc-biblioentry` and
/// `doc-endnote` roles).
pub(crate) fn deprecated_role(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(raw) = cx.doc.elements.get(el).and_then(role_attr) else {
            continue;
        };
        if raw.trim().is_empty() || screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        let Some(role) = roles::resolve_role_attr(raw) else {
            continue;
        };
        if roles::role_spec(role).is_some_and(|s| s.deprecated) {
            t.fail(node(
                cx.doc,
                el,
                format!("The role \"{role}\" is deprecated in ARIA 1.2; use a current role."),
            ));
        }
    }
    t.finish()
}

/// The document-structure roles axe's `getElementUnallowedRoles` treats as bound to a type
/// (its `dpubRoles`): each may only be used on an element whose implicit role is the role's own
/// superclass type — `doc-endnote` is a `listitem`, so it may go on an `li` and not on a `div`.
const DPUB_TYPED: &[&str] = &[
    "doc-backlink",
    "doc-biblioentry",
    "doc-biblioref",
    "doc-cover",
    "doc-endnote",
    "doc-glossref",
    "doc-noteref",
];

/// `aria-allowed-role`: ARIA in HTML says which roles an element may take. An element not
/// restricted by the table (a `div`, a `span`) may take any role — except a document-structure
/// role, whose type must match the element's implicit role. Not limited to visible elements, as
/// in axe: axe selects every element whose `role` names a usable role (`getExplicitRole`), and an
/// element whose role is unusable is left to `aria-roles`.
///
/// The facts the rule reads — the `role` attribute, the tag, the attributes the element's
/// allowed-role list varies on, and the element's implicit role — are all computable. The one
/// undecided path is axe's own: a hidden element whose role is not allowed is a review, not a
/// failure, because axe cannot say what a screen reader made of the hidden role.
pub(crate) fn allowed_role(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        let Some(role) = role_attr(e).and_then(roles::resolve_role_attr) else {
            continue;
        };
        t.select();
        let implicit = native_role(e);
        if role == "none" || role == "presentation" || implicit == Some(role) {
            continue;
        }
        let why = if DPUB_TYPED.contains(&role) {
            let wanted = roles::role_spec(role).map(|s| s.kind).unwrap_or_default();
            if implicit == Some(wanted) {
                None
            } else {
                let has = match implicit {
                    Some(r) => format!(
                        "the implicit role of this <{}> element is \"{r}\"",
                        tag(cx.doc, el)
                    ),
                    None => format!("this <{}> element has no implicit role", tag(cx.doc, el)),
                };
                Some(format!(
                    "The document role \"{role}\" may only be used on an element whose implicit role is \"{wanted}\", and {has}."
                ))
            }
        } else {
            match roles::html_allowed_roles(e) {
                Some(allowed) if !allowed.contains(&role) => Some(format!(
                    "The role \"{role}\" is not allowed on a <{}> element.",
                    tag(cx.doc, el)
                )),
                _ => None,
            }
        };
        let Some(why) = why else {
            continue;
        };
        if screen_hidden(&nc, cx.doc, el) {
            t.review(node(
                cx.doc,
                el,
                format!("{why} The element is hidden from assistive technology, so axe asks for a review instead of reporting a failure."),
            ));
            continue;
        }
        t.fail(node(cx.doc, el, why));
    }
    t.finish()
}

/// `aria-text`: `role="text"` is for text that has no focusable content.
pub(crate) fn text_role(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        if role_attr(e).map(str::trim) != Some("text") || screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        let focusable = focusable_descendants(cx.doc, el);
        if !focusable.is_empty() {
            t.fail(node_related(
                cx.doc,
                el,
                "A role=\"text\" element contains focusable content; give the focusable content its own role.",
                &focusable,
            ));
        }
    }
    t.finish()
}

/// The focusable elements below `el`.
pub(crate) fn focusable_descendants(doc: &Document, el: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut stack = element_children(doc, el);
    while let Some(c) = stack.pop() {
        if is_focusable(doc, c)
            && doc
                .elements
                .get(c)
                .is_some_and(|e| e.attr("disabled").is_none())
        {
            out.push(c);
        }
        stack.extend(element_children(doc, c));
    }
    out.sort_unstable();
    out
}

/// One element that owns children for a role: its element index, its role if any, and the
/// global `aria-*` attribute or `tabindex` that made it count without a role.
struct Owned {
    el: usize,
    role: Option<&'static str>,
    attr: Option<&'static str>,
}

/// The owned elements of `el` that matter for `required` (axe's `getOwnedVirtual` walk). Hidden
/// elements are skipped; an element with no role and no global attribute or focus is looked
/// through; so is a `group`/`rowgroup` the role itself requires.
fn owned_elements(
    doc: &Document,
    nc: &crate::a11y::NameComputer<'_>,
    ids: &std::collections::HashMap<String, usize>,
    el: usize,
    spec: &RoleSpec,
) -> Vec<Owned> {
    let mut out = Vec::new();
    let mut queue = element_children(doc, el);
    queue.extend(owns_targets(doc, ids, el));
    let mut steps = 0usize;
    let mut head = 0usize;
    while head < queue.len() && steps < 20_000 {
        let c = queue[head];
        head += 1;
        steps += 1;
        if screen_hidden(nc, doc, c) {
            continue;
        }
        let role = meaningful_role(doc, c);
        let global = doc.elements.get(c).and_then(global_aria_attr);
        let focusable = is_focusable(doc, c);
        let transparent =
            role.is_some_and(|r| (r == "group" || r == "rowgroup") && spec.owned.contains(&r));
        if (role.is_none() && global.is_none() && !focusable) || transparent {
            queue.extend(element_children(doc, c));
            queue.extend(owns_targets(doc, ids, c));
        } else if role.is_some() || global.is_some() || focusable {
            out.push(Owned {
                el: c,
                role,
                attr: global.or(focusable.then_some("tabindex")),
            });
        }
    }
    out
}

/// The elements `el` owns through its `aria-owns` ids.
fn owns_targets(
    doc: &Document,
    ids: &std::collections::HashMap<String, usize>,
    el: usize,
) -> Vec<usize> {
    doc.elements
        .get(el)
        .and_then(|e| e.attr("aria-owns"))
        .map(|v| {
            v.split_whitespace()
                .filter_map(|id| ids.get(id).copied())
                .collect()
        })
        .unwrap_or_default()
}

/// `aria-required-children`: a role that must own certain children must own one of them, and
/// may own no child whose role is outside that list. An empty list-like role is a review.
pub(crate) fn required_children(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let ids = id_map(cx.doc);
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        let Some(role) = role_attr(e).and_then(roles::resolve_role_attr) else {
            continue;
        };
        let Some(spec) = roles::role_spec(role) else {
            continue;
        };
        if spec.owned.is_empty() || screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        let owned = owned_elements(cx.doc, &nc, &ids, el, spec);
        let unallowed: Vec<usize> = owned
            .iter()
            .filter(|o| !o.role.is_some_and(|r| spec.owned.contains(&r)))
            .map(|o| o.el)
            .collect();
        if !unallowed.is_empty() {
            let kinds: Vec<String> = owned
                .iter()
                .filter(|o| !o.role.is_some_and(|r| spec.owned.contains(&r)))
                .map(|o| match (o.role, o.attr) {
                    (Some(r), _) => format!("[role={r}]"),
                    (None, Some(a)) => format!("{}[{a}]", tag(cx.doc, o.el)),
                    (None, None) => tag(cx.doc, o.el),
                })
                .collect();
            t.fail(node_related(
                cx.doc,
                el,
                format!(
                    "Role \"{role}\" owns children that are not allowed: {}. Its children must be one of: {}.",
                    kinds.join(", "),
                    spec.owned.join(", ")
                ),
                &unallowed,
            ));
            continue;
        }
        if owned
            .iter()
            .any(|o| o.role.is_some_and(|r| spec.owned.contains(&r)))
        {
            continue;
        }
        if e.attr("aria-busy").map(str::trim) == Some("true") {
            continue;
        }
        if REVIEW_EMPTY.contains(&role) && owned.is_empty() {
            t.review(node(
                cx.doc,
                el,
                format!("Role \"{role}\" has no children yet; check that it is populated."),
            ));
            continue;
        }
        t.fail(node(
            cx.doc,
            el,
            format!(
                "Role \"{role}\" must contain one of: {}.",
                spec.owned.join(", ")
            ),
        ));
    }
    t.finish()
}

/// `aria-required-parent`: a role that needs a context (`option` in a `listbox`, `tab` in a
/// `tablist`, ...) must have one of its context roles as an ancestor, or as an owner through
/// `aria-owns`.
pub(crate) fn required_parent(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        let Some(role) = role_attr(e).and_then(roles::resolve_role_attr) else {
            continue;
        };
        let Some(spec) = roles::role_spec(role) else {
            continue;
        };
        if spec.context.is_empty() || screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        if context_ok(cx.doc, el, spec.context, false) {
            continue;
        }
        let owners = aria_owners(cx.doc, el);
        if owners
            .iter()
            .any(|o| context_ok(cx.doc, *o, spec.context, true))
        {
            continue;
        }
        t.fail(node(
            cx.doc,
            el,
            format!(
                "Role \"{role}\" must be inside an element with one of these roles: {}.",
                spec.context.join(", ")
            ),
        ));
    }
    t.finish()
}

/// Walks up from `start` (itself too, when `include_self`). A role-less ancestor is looked
/// through, and so is a `group` when the required context allows one; any other role decides.
fn context_ok(doc: &Document, start: usize, context: &[&str], include_self: bool) -> bool {
    let allows_group = context.contains(&"group");
    let mut cur = if include_self {
        Some(start)
    } else {
        doc.elements.get(start).and_then(|e| e.node.parent)
    };
    while let Some(a) = cur {
        match meaningful_role(doc, a) {
            None => {}
            Some("group") if allows_group => {}
            Some(r) if context.contains(&r) => return true,
            Some(_) => return false,
        }
        cur = doc.elements.get(a).and_then(|e| e.node.parent);
    }
    false
}

/// The elements whose `aria-owns` names `el` or one of its ancestors by id.
fn aria_owners(doc: &Document, el: usize) -> Vec<usize> {
    let mut ids: Vec<String> = Vec::new();
    for a in std::iter::once(el).chain(ancestors(doc, el)) {
        if let Some(id) = doc.elements.get(a).and_then(|e| e.id.clone()) {
            ids.push(id);
        }
    }
    if ids.is_empty() {
        return Vec::new();
    }
    elements(doc)
        .into_iter()
        .filter(|o| {
            doc.elements
                .get(*o)
                .and_then(|e| e.attr("aria-owns"))
                .is_some_and(|v| {
                    v.split_whitespace()
                        .any(|t| ids.iter().any(|id| id.as_str() == t))
                })
        })
        .collect()
}
