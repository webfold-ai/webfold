//! Rules for lists and definition lists: `list`, `listitem`, `definition-list` and `dlitem`.

use super::util::{explicit_role, has_role_attr, node, parent_of, tag_of, verdict, View};
use crate::a11y::is_valid_aria_role;
use crate::dom::ChildRef;
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};

const DL_ROLES: &[&str] = &["definition", "term", "list"];

pub(super) const LIST: RuleDef = RuleDef {
    id: "list",
    impact: "serious",
    tags: &[
        "cat.structure",
        "wcag2a",
        "wcag131",
        "EN-301-549",
        "EN-9.1.3.1",
        "RGAAv4",
        "RGAA-9.3.1",
    ],
    check: check_list,
};

pub(super) const LISTITEM: RuleDef = RuleDef {
    id: "listitem",
    impact: "serious",
    tags: &[
        "cat.structure",
        "wcag2a",
        "wcag131",
        "EN-301-549",
        "EN-9.1.3.1",
        "RGAAv4",
        "RGAA-9.3.1",
    ],
    check: check_listitem,
};

pub(super) const DEFINITION_LIST: RuleDef = RuleDef {
    id: "definition-list",
    impact: "serious",
    tags: &[
        "cat.structure",
        "wcag2a",
        "wcag131",
        "EN-301-549",
        "EN-9.1.3.1",
        "RGAAv4",
        "RGAA-9.3.3",
    ],
    check: check_definition_list,
};

pub(super) const DLITEM: RuleDef = RuleDef {
    id: "dlitem",
    impact: "serious",
    tags: &[
        "cat.structure",
        "wcag2a",
        "wcag131",
        "EN-301-549",
        "EN-9.1.3.1",
        "RGAAv4",
        "RGAA-9.3.3",
    ],
    check: check_dlitem,
};

/// The role an element plays in the list: its explicit role when valid, else its implicit role.
fn item_role(doc: &crate::dom::Document, el: usize) -> Option<String> {
    if let Some(r) = explicit_role(doc, el).filter(|r| is_valid_aria_role(r)) {
        return Some(r);
    }
    (tag_of(doc, el) == "li").then(|| "listitem".to_string())
}

fn check_list(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let lists = view.visible_elements(|el| {
        matches!(tag_of(cx.doc, el).as_str(), "ul" | "ol") && !has_role_attr(cx.doc, el)
    });
    if lists.is_empty() {
        return Outcome::NotApplicable;
    }
    let bad = lists
        .into_iter()
        .filter_map(|list| list_problem(&view, list).map(|why| node(cx.doc, list, why)))
        .collect();
    verdict(bad)
}

/// Why a `ul` or `ol` is not a valid list, if it is not.
fn list_problem(view: &View<'_>, list: usize) -> Option<&'static str> {
    let doc = view.doc;
    let children = doc.elements.get(list)?.node.children.clone();
    let mut has_text = false;
    let mut bad_child = false;
    let mut bad_role = false;
    let mut item_role_seen = false;
    let mut any_visible = false;
    for c in &children {
        match c {
            ChildRef::Text(i) => {
                if doc
                    .nodes
                    .get(*i)
                    .is_some_and(|n| !n.node_value.trim().is_empty())
                {
                    has_text = true;
                }
            }
            ChildRef::Element(child) => {
                let child = *child;
                if view.hidden(child) {
                    continue;
                }
                any_visible = true;
                let is_li = tag_of(doc, child) == "li";
                let is_item = item_role(doc, child).as_deref() == Some("listitem");
                if !is_li && !is_item {
                    bad_child = true;
                }
                if is_li && !is_item {
                    bad_role = true;
                }
                if is_item {
                    item_role_seen = true;
                }
            }
        }
    }
    if has_text {
        return Some("The list holds text directly; only list items may be its children.");
    }
    if bad_child {
        return Some("The list has a child that is not a list item (li).");
    }
    if !any_visible || item_role_seen {
        return None;
    }
    bad_role.then_some("Every list item has a role other than listitem, so the list has no items.")
}

fn check_listitem(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let items =
        view.visible_elements(|el| tag_of(cx.doc, el) == "li" && !has_role_attr(cx.doc, el));
    if items.is_empty() {
        return Outcome::NotApplicable;
    }
    let bad = items
        .into_iter()
        .filter(|&li| parent_of(cx.doc, li).is_some_and(|p| !list_parent_ok(cx.doc, p)))
        .map(|li| {
            node(
                cx.doc,
                li,
                "The list item is not inside a ul, ol or menu element.",
            )
        })
        .collect();
    verdict(bad)
}

fn list_parent_ok(doc: &crate::dom::Document, parent: usize) -> bool {
    let role = explicit_role(doc, parent);
    if matches!(role.as_deref(), Some("presentation" | "none" | "list")) {
        return true;
    }
    if role.as_deref().is_some_and(is_valid_aria_role) {
        return false;
    }
    matches!(tag_of(doc, parent).as_str(), "ul" | "ol" | "menu")
}

fn check_definition_list(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let lists =
        view.visible_elements(|el| tag_of(cx.doc, el) == "dl" && !has_role_attr(cx.doc, el));
    if lists.is_empty() {
        return Outcome::NotApplicable;
    }
    let bad = lists
        .into_iter()
        .filter_map(|dl| dl_problem(&view, dl).map(|why| node(cx.doc, dl, why)))
        .collect();
    verdict(bad)
}

/// Why a `dl` is malformed, if it is: its dt and dd children must pair up (a dt then a dd), and
/// nothing else but dt, dd or a role-less div group may sit directly inside it.
fn dl_problem(view: &View<'_>, dl: usize) -> Option<&'static str> {
    let doc = view.doc;
    let children = doc.elements.get(dl)?.node.children.clone();

    let mut seen_dt = false;
    let mut paired = false;
    let mut any_dt_dd = false;
    for c in &children {
        if let ChildRef::Element(i) = c {
            match tag_of(doc, *i).as_str() {
                "dt" => {
                    seen_dt = true;
                    any_dt_dd = true;
                }
                "dd" => {
                    any_dt_dd = true;
                    if seen_dt {
                        paired = true;
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    if !paired && any_dt_dd {
        return Some("The definition list does not pair each dt with a dd after it.");
    }

    let mut has_text = false;
    let mut candidates = Vec::new();
    for c in &children {
        match c {
            ChildRef::Text(i) => {
                if doc
                    .nodes
                    .get(*i)
                    .is_some_and(|n| !n.node_value.trim().is_empty())
                {
                    has_text = true;
                }
            }
            ChildRef::Element(i) => {
                let i = *i;
                if tag_of(doc, i) == "div" && explicit_role(doc, i).is_none() {
                    for g in doc
                        .elements
                        .get(i)
                        .map(|e| e.node.children.clone())
                        .unwrap_or_default()
                    {
                        match g {
                            ChildRef::Text(t) => {
                                if doc
                                    .nodes
                                    .get(t)
                                    .is_some_and(|n| !n.node_value.trim().is_empty())
                                {
                                    has_text = true;
                                }
                            }
                            ChildRef::Element(e) => candidates.push(e),
                        }
                    }
                } else {
                    candidates.push(i);
                }
            }
        }
    }
    let mut bad_child = false;
    for el in candidates {
        if view.hidden(el) {
            continue;
        }
        let tag = tag_of(doc, el);
        let role = explicit_role(doc, el);
        if (tag != "dt" && tag != "dd") || role.is_some() {
            let allowed = role.as_deref().is_some_and(|r| DL_ROLES.contains(&r));
            if !allowed {
                bad_child = true;
            }
        }
    }
    if has_text {
        return Some("The definition list holds text directly.");
    }
    bad_child.then_some("The definition list holds an element other than dt, dd or a div group.")
}

fn check_dlitem(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let items = view.visible_elements(|el| {
        matches!(tag_of(cx.doc, el).as_str(), "dt" | "dd") && !has_role_attr(cx.doc, el)
    });
    if items.is_empty() {
        return Outcome::NotApplicable;
    }
    let bad = items
        .into_iter()
        .filter(|&el| !dlitem_parent_ok(cx.doc, el))
        .map(|el| {
            node(
                cx.doc,
                el,
                "The dt or dd is not inside a dl element, so it has no definition list to belong to.",
            )
        })
        .collect();
    verdict(bad)
}

fn dlitem_parent_ok(doc: &crate::dom::Document, el: usize) -> bool {
    let Some(mut parent) = parent_of(doc, el) else {
        return true;
    };
    if tag_of(doc, parent) == "div"
        && matches!(
            explicit_role(doc, parent).as_deref(),
            None | Some("presentation" | "none")
        )
    {
        match parent_of(doc, parent) {
            Some(p) => parent = p,
            None => return false,
        }
    }
    if tag_of(doc, parent) != "dl" {
        return false;
    }
    matches!(
        explicit_role(doc, parent).as_deref(),
        None | Some("presentation" | "none" | "list")
    )
}
