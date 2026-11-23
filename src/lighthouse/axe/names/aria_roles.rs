//! Names of elements that take their role from a `role` attribute, links, the label-versus-name
//! match, and identical links.

use crate::lighthouse::axe::aria::roles;
use crate::lighthouse::axe::aria::support::{
    attr_nonblank, elements, explicit_name, is_presentational, node, role_attr, screen_hidden, tag,
    Names, Tally,
};
use crate::lighthouse::axe::{AxeCx, Outcome};
use std::collections::BTreeMap;

/// How a role may be named: from anything (content included), or only from an attribute or a
/// title (`aria-label`, `aria-labelledby`, `title`).
#[derive(Clone, Copy)]
enum Source {
    Any,
    Explicit,
}

/// Checks every element whose explicit role is one of `wanted`.
fn named_roles(cx: &AxeCx<'_>, wanted: &[&str], source: Source, what: &str) -> Outcome {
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
        if !wanted.contains(&role) || screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        let named = match source {
            Source::Any => !nc.name(el).is_empty(),
            Source::Explicit => explicit_name(&nc, cx.doc, el),
        };
        if !named {
            t.fail(node(
                cx.doc,
                el,
                format!("The {what} with role \"{role}\" has no accessible name; add an aria-label, an aria-labelledby or visible text."),
            ));
        }
    }
    t.finish()
}

/// `aria-command-name`: a link, button or menu item role needs a name.
pub(crate) fn command_name(cx: &AxeCx<'_>) -> Outcome {
    named_roles(cx, &["link", "button", "menuitem"], Source::Any, "command")
}

/// `aria-dialog-name`: a dialog must be named by an attribute or title (its content does not
/// name it).
pub(crate) fn dialog_name(cx: &AxeCx<'_>) -> Outcome {
    named_roles(cx, &["dialog", "alertdialog"], Source::Explicit, "dialog")
}

/// `aria-meter-name`: a meter must be named by an attribute or title.
pub(crate) fn meter_name(cx: &AxeCx<'_>) -> Outcome {
    named_roles(cx, &["meter"], Source::Explicit, "meter")
}

/// `aria-progressbar-name`: a progress bar must be named by an attribute or title.
pub(crate) fn progressbar_name(cx: &AxeCx<'_>) -> Outcome {
    named_roles(cx, &["progressbar"], Source::Explicit, "progress bar")
}

/// `aria-tooltip-name`: a tooltip needs a name, from its text or an attribute.
pub(crate) fn tooltip_name(cx: &AxeCx<'_>) -> Outcome {
    named_roles(cx, &["tooltip"], Source::Any, "tooltip")
}

/// `aria-treeitem-name`: a tree item needs a name, from its text or an attribute.
pub(crate) fn treeitem_name(cx: &AxeCx<'_>) -> Outcome {
    named_roles(cx, &["treeitem"], Source::Any, "tree item")
}

/// `link-name`: a link with an `href` needs an accessible name.
pub(crate) fn link_name(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        if tag(cx.doc, el) != "a" || e.attr("href").is_none() {
            continue;
        }
        if screen_hidden(&nc, cx.doc, el) || is_presentational(cx.doc, el) {
            continue;
        }
        t.select();
        if nc.name(el).is_empty() {
            t.fail(node(
                cx.doc,
                el,
                "The link has no accessible name; add visible text, an aria-label, an aria-labelledby or a title.",
            ));
        }
    }
    t.finish()
}

/// The lowercase words of `s`, split on anything that is not a letter or digit.
fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// `label-content-name-mismatch`: a widget named with `aria-label` or `aria-labelledby` should
/// contain its visible text, so a speech-input user can say what they see.
pub(crate) fn label_content_name_mismatch(cx: &AxeCx<'_>) -> Outcome {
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
        let is_widget = roles::role_spec(role).is_some_and(|s| s.kind == "widget");
        let attr_named = attr_nonblank(e, "aria-label").is_some()
            || attr_nonblank(e, "aria-labelledby").is_some();
        if !is_widget || !attr_named || screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        let visible = words(&cx.doc.inner_text(el));
        if visible.is_empty() {
            continue;
        }
        t.select();
        let name = words(&nc.name(el));
        let missing: Vec<&String> = visible.iter().filter(|w| !name.contains(w)).collect();
        if !missing.is_empty() {
            t.fail(node(
                cx.doc,
                el,
                format!(
                    "The accessible name does not contain the visible text (missing: {}); include the visible text in the name.",
                    missing.iter().map(|w| w.as_str()).collect::<Vec<_>>().join(", ")
                ),
            ));
        }
    }
    t.finish()
}

/// `identical-links-same-purpose`: links with the same name but different addresses need a
/// review, since whether they serve the same purpose cannot be decided from the page. Links with
/// the same name and the same address pass.
pub(crate) fn identical_links_same_purpose(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    let mut groups: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        let is_link = matches!(tag(cx.doc, el).as_str(), "a" | "area") && e.attr("href").is_some()
            || role_attr(e).and_then(roles::resolve_role_attr) == Some("link");
        if !is_link {
            continue;
        }
        t.select();
        let name = nc.name(el).trim().to_lowercase();
        if name.is_empty() {
            continue;
        }
        let href = e.attr("href").unwrap_or("").trim().to_string();
        groups.entry(name).or_default().push((el, href));
    }
    for members in groups.values() {
        if members.len() < 2 {
            continue;
        }
        let first = &members[0].1;
        if members.iter().all(|(_, h)| h == first) {
            continue;
        }
        for (el, _) in members {
            t.review(node(
                cx.doc,
                *el,
                format!(
                    "This link has the same name as {} other link(s) but a different address; check whether they serve the same purpose.",
                    members.len() - 1
                ),
            ));
        }
    }
    t.finish()
}
