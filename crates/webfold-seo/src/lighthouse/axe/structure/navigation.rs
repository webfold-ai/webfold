//! Rules for keyboard and landmark navigation: `accesskeys`, `bypass`, `focus-order-semantics`,
//! `landmark-one-main`, `scrollable-region-focusable`, `skip-link` and `tabindex`.

use super::util::{
    all_elements, attr, descendants, element_children, has_attr, html_element, leading_int, node,
    node_related, tag_of, text_of, undecided, verdict, View,
};
use crate::css::parse_length_px;
use crate::dom::Document;
use crate::layout::ElementRect;
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};
use std::collections::HashMap;

pub(super) const ACCESSKEYS: RuleDef = RuleDef {
    id: "accesskeys",
    impact: "serious",
    tags: &["cat.keyboard", "best-practice"],
    check: check_accesskeys,
};

pub(super) const BYPASS: RuleDef = RuleDef {
    id: "bypass",
    impact: "serious",
    tags: &[
        "cat.keyboard",
        "wcag2a",
        "wcag241",
        "section508",
        "section508.22.o",
        "TTv5",
        "TT9.a",
        "EN-301-549",
        "EN-9.2.4.1",
        "RGAAv4",
        "RGAA-12.7.1",
    ],
    check: check_bypass,
};

pub(super) const FOCUS_ORDER_SEMANTICS: RuleDef = RuleDef {
    id: "focus-order-semantics",
    impact: "minor",
    tags: &[
        "cat.keyboard",
        "best-practice",
        "RGAAv4",
        "RGAA-12.8.1",
        "experimental",
    ],
    check: check_focus_order_semantics,
};

pub(super) const LANDMARK_ONE_MAIN: RuleDef = RuleDef {
    id: "landmark-one-main",
    impact: "moderate",
    tags: &["cat.semantics", "best-practice"],
    check: check_landmark_one_main,
};

pub(super) const SCROLLABLE_REGION_FOCUSABLE: RuleDef = RuleDef {
    id: "scrollable-region-focusable",
    impact: "serious",
    tags: &[
        "cat.keyboard",
        "wcag2a",
        "wcag211",
        "wcag213",
        "TTv5",
        "TT4.a",
        "EN-301-549",
        "EN-9.2.1.1",
        "EN-9.2.1.3",
        "RGAAv4",
        "RGAA-7.3.2",
    ],
    check: check_scrollable_region_focusable,
};

pub(super) const SKIP_LINK: RuleDef = RuleDef {
    id: "skip-link",
    impact: "moderate",
    tags: &["cat.keyboard", "best-practice", "RGAAv4", "RGAA-12.7.1"],
    check: check_skip_link,
};

pub(super) const TABINDEX: RuleDef = RuleDef {
    id: "tabindex",
    impact: "serious",
    tags: &["cat.keyboard", "best-practice"],
    check: check_tabindex,
};

/// An `href` that names a fragment of this page with at least one character after `#`.
fn fragment_of(href: &str) -> Option<&str> {
    let frag = href.strip_prefix('#').or_else(|| href.strip_prefix("/#"))?;
    (!frag.is_empty()).then_some(frag)
}

fn check_accesskeys(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let keyed: Vec<(usize, String)> = view
        .visible_elements(|el| has_nonempty_attr(cx.doc, el, "accesskey"))
        .into_iter()
        .filter_map(|el| attr(cx.doc, el, "accesskey").map(|k| (el, k.to_uppercase())))
        .collect();
    if keyed.is_empty() {
        return Outcome::NotApplicable;
    }
    // The first element holding each key is the one reported; later holders are its related nodes.
    let mut first_of: HashMap<String, usize> = HashMap::new();
    let mut groups: Vec<(usize, String, Vec<usize>)> = Vec::new();
    for (el, key) in keyed {
        match first_of.get(&key) {
            Some(&idx) => groups[idx].2.push(el),
            None => {
                first_of.insert(key.clone(), groups.len());
                groups.push((el, key, Vec::new()));
            }
        }
    }
    let bad = groups
        .into_iter()
        .filter(|(_, _, dups)| !dups.is_empty())
        .map(|(el, key, dups)| {
            node_related(
                cx.doc,
                el,
                &format!("The access key {key} is used by more than one element; each access key should be unique."),
                &dups,
            )
        })
        .collect();
    verdict(bad)
}

/// True when the attribute is present and not the empty string (axe drops empty access keys).
fn has_nonempty_attr(doc: &Document, el: usize, name: &str) -> bool {
    attr(doc, el, name).is_some_and(|v| !v.is_empty())
}

fn check_bypass(cx: &AxeCx<'_>) -> Outcome {
    let doc = cx.doc;
    let Some(html) = html_element(doc) else {
        return Outcome::NotApplicable;
    };
    let links: Vec<usize> = all_elements(doc)
        .into_iter()
        .filter(|&el| tag_of(doc, el) == "a" && has_attr(doc, el, "href"))
        .collect();
    if links.is_empty() {
        return Outcome::NotApplicable;
    }
    let internal_link = links.iter().any(|&a| {
        attr(doc, a, "href").is_some_and(|h| {
            h.strip_prefix('#')
                .and_then(|rest| rest.chars().next())
                .is_some_and(|c| c != '/' && c != '!')
        })
    });
    if internal_link {
        return Outcome::Pass;
    }
    let header = all_elements(doc).into_iter().any(|el| {
        let plain_heading = matches!(
            tag_of(doc, el).as_str(),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
        ) && !has_attr(doc, el, "role");
        plain_heading || attr(doc, el, "role").as_deref() == Some("heading")
    });
    if header {
        return Outcome::Pass;
    }
    let landmark = all_elements(doc)
        .into_iter()
        .any(|el| tag_of(doc, el) == "main" || attr(doc, el, "role").as_deref() == Some("main"));
    if landmark {
        return Outcome::Pass;
    }
    // axe's bypass rule is reviewOnFail: a failure is a request for a person to review.
    undecided(vec![node(
        doc,
        html,
        "The page has no internal skip link, heading or main landmark that lets keyboard users bypass repeated blocks.",
    )])
}

fn check_landmark_one_main(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let Some(html) = html_element(doc) else {
        return Outcome::NotApplicable;
    };
    // axe's `page-has-main` holds when a main landmark is visible to assistive technology; a
    // `<main>` the page hides — inside a `body` with `aria-hidden="true"`, under `display:none`
    // — is not one, and the rule fails as it does in axe.
    let has_main = all_elements(doc).into_iter().any(|el| {
        ((tag_of(doc, el) == "main" && !has_attr(doc, el, "role"))
            || attr(doc, el, "role").as_deref() == Some("main"))
            && !view.hidden(el)
    });
    if has_main {
        Outcome::Pass
    } else {
        verdict(vec![node(
            doc,
            html,
            "The page has no main landmark; wrap the primary content in a main element.",
        )])
    }
}

/// True when the element sits outside the emulated viewport, or is hidden off-screen by its
/// style (negative left or top on an absolutely or fixed positioned box).
fn is_offscreen(view: &View<'_>, el: usize) -> bool {
    if let Some(r) = view.rect(el) {
        let (vw, vh) = view.viewport;
        return r.w == 0 || r.h == 0 || r.x + r.w <= 0 || r.y + r.h <= 0 || r.x >= vw || r.y >= vh;
    }
    let st = view.style(el);
    let positioned = matches!(st.get("position"), Some("absolute" | "fixed"));
    positioned
        && ["left", "top"].iter().any(|p| {
            st.get(p)
                .and_then(|v| parse_length_px(v, 16.0))
                .is_some_and(|px| px < 0.0)
        })
}

fn check_skip_link(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let links = view.visible_elements(|el| {
        tag_of(doc, el) == "a"
            && attr(doc, el, "href")
                .as_deref()
                .and_then(fragment_of)
                .is_some()
            && !text_of(doc, el, None).is_empty()
            && is_offscreen(&view, el)
    });
    if links.is_empty() {
        return Outcome::NotApplicable;
    }
    let mut violations = Vec::new();
    let mut unknown = Vec::new();
    for link in links {
        let href = attr(doc, link, "href").unwrap_or_default();
        let Some(frag) = fragment_of(&href) else {
            continue;
        };
        match doc
            .get_element_by_id(frag)
            .or_else(|| named_anchor(doc, frag))
        {
            None => violations.push(node(
                doc,
                link,
                "The skip link points to a fragment that does not exist on the page.",
            )),
            Some(target) if view.hidden(target) => unknown.push(node(
                doc,
                link,
                "The skip link points to a target that is hidden from assistive technology.",
            )),
            Some(_) => {}
        }
    }
    if !violations.is_empty() {
        verdict(violations)
    } else {
        undecided(unknown)
    }
}

/// An `a` element whose `name` is the fragment, the older way to name an anchor target.
fn named_anchor(doc: &Document, frag: &str) -> Option<usize> {
    all_elements(doc)
        .into_iter()
        .find(|&el| tag_of(doc, el) == "a" && attr(doc, el, "name").as_deref() == Some(frag))
}

fn check_tabindex(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let elements = view.visible_elements(|el| has_attr(doc, el, "tabindex"));
    if elements.is_empty() {
        return Outcome::NotApplicable;
    }
    let bad = elements
        .into_iter()
        .filter(|&el| {
            attr(doc, el, "tabindex")
                .as_deref()
                .and_then(leading_int)
                .is_some_and(|n| n > 0)
        })
        .map(|el| {
            node(
                doc,
                el,
                "The tabindex is greater than 0, which puts this element out of the natural tab order.",
            )
        })
        .collect();
    verdict(bad)
}

// ── focus-order-semantics ───────────────────────────────────────────────────────────────

/// The widget roles: the roles a keyboard user operates.
const WIDGET_ROLES: &[&str] = &[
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
    "textbox",
    "treeitem",
];

/// The composite widget roles: the roles that hold other widgets.
const COMPOSITE_ROLES: &[&str] = &[
    "combobox",
    "grid",
    "listbox",
    "menu",
    "menubar",
    "radiogroup",
    "tablist",
    "tree",
    "treegrid",
];

/// The roles a scrollable region may carry.
const SCROLLABLE_ROLES: &[&str] = &[
    "alert",
    "alertdialog",
    "application",
    "article",
    "complementary",
    "contentinfo",
    "dialog",
    "form",
    "log",
    "main",
    "navigation",
    "region",
    "status",
    "tabpanel",
    "tooltip",
];

/// The tags a scrollable region may be.
const SCROLLABLE_TAGS: &[&str] = &["article", "aside", "nav", "section"];

/// axe's `isNativelyFocusable`: the elements that are focusable without a `tabindex`.
fn natively_focusable(doc: &Document, el: usize) -> bool {
    let Some(e) = doc.elements.get(el) else {
        return false;
    };
    if e.attr("disabled").is_some() || e.attr("hidden").is_some() {
        return false;
    }
    match e.tag_name.to_ascii_lowercase().as_str() {
        "a" | "area" => e.attr("href").is_some(),
        "input" => !e
            .attr("type")
            .is_some_and(|t| t.eq_ignore_ascii_case("hidden")),
        "textarea" | "select" | "summary" | "button" => true,
        "details" => !element_children(doc, el)
            .iter()
            .any(|&c| tag_of(doc, c) == "summary"),
        _ => false,
    }
}

/// The element is in the focus order, but would not be if its `tabindex` were gone.
fn inserted_into_focus_order(view: &View<'_>, el: usize) -> bool {
    let Some(tabindex) = attr(view.doc, el, "tabindex").and_then(|v| leading_int(&v)) else {
        return false;
    };
    tabindex > -1 && view.focusable(el) && !natively_focusable(view.doc, el)
}

/// The element's explicit role is a widget or a composite widget.
fn has_widget_role(doc: &Document, el: usize) -> bool {
    let Some(role) = super::util::explicit_role_strict(doc, el) else {
        return false;
    };
    WIDGET_ROLES.contains(&role.as_str()) || COMPOSITE_ROLES.contains(&role.as_str())
}

/// The element's role or tag says that a scrollable region belongs there.
fn valid_scrollable_semantics(doc: &Document, el: usize) -> bool {
    if let Some(role) = super::util::explicit_role_strict(doc, el) {
        if SCROLLABLE_ROLES.contains(&role.as_str()) {
            return true;
        }
    }
    SCROLLABLE_TAGS.contains(&tag_of(doc, el).as_str())
}

/// `focus-order-semantics`: an element that is in the focus order needs a role that says what
/// it is.
///
/// **Facts read:** the `tabindex` attribute, whether the element is focusable, whether it is
/// focusable without a `tabindex`, and its explicit role. All of them are in the document, so
/// the rule has no undecided case.
fn check_focus_order_semantics(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let candidates: Vec<usize> = view.visible_elements(|el| {
        matches!(
            tag_of(doc, el).as_str(),
            "div" | "p" | "span" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
        ) || super::util::explicit_role(doc, el).as_deref() == Some("heading")
    });
    let inserted: Vec<usize> = candidates
        .into_iter()
        .filter(|&el| inserted_into_focus_order(&view, el))
        .collect();
    if inserted.is_empty() {
        return Outcome::NotApplicable;
    }
    let bad = inserted
        .into_iter()
        .filter(|&el| !has_widget_role(doc, el) && !valid_scrollable_semantics(doc, el))
        .map(|el| {
            node(
                doc,
                el,
                "This element is in the focus order but has no role that says what it is; give it a widget role, or a role that fits a scrollable region.",
            )
        })
        .collect();
    verdict(bad)
}

// ── scrollable-region-focusable ─────────────────────────────────────────────────────────

/// What the layout says about the element's scroll.
enum Scroll {
    /// The content fits: the element does not scroll.
    NoScroll,
    /// The content does not fit: the element scrolls.
    Scrolls,
    /// The layout did not say.
    Unknown,
}

/// The element may scroll: its overflow lets a scrollbar appear.
fn could_scroll(view: &View<'_>, el: usize) -> bool {
    let style = view.style(el);
    // The `overflow` shorthand sets both axes; webfold's cascade does not expand it, so it is
    // read as well as the two longhands.
    ["overflow", "overflow-x", "overflow-y"].iter().any(|p| {
        style
            .get(p)
            .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "auto" | "scroll"))
    })
}

/// The element scrolls when the text inside it reaches past its box.
fn scroll_state(view: &View<'_>, el: usize, rects: &HashMap<usize, ElementRect>) -> Scroll {
    let doc = view.doc;
    if view.rects.is_empty() {
        return Scroll::Unknown;
    }
    let Some(rect) = rects.get(&el) else {
        return Scroll::Unknown;
    };
    for d in descendants(doc, el) {
        let Some(r) = rects.get(&d) else { continue };
        if text_of(doc, d, None).trim().is_empty() {
            continue;
        }
        if r.x < rect.x
            || r.y < rect.y
            || r.x + r.w > rect.x + rect.w
            || r.y + r.h > rect.y + rect.h
        {
            return Scroll::Scrolls;
        }
    }
    Scroll::NoScroll
}

/// `scrollable-region-focusable`: a region that scrolls must be reachable with the keyboard.
///
/// **Facts read:** the `overflow` of the element, the boxes the layout produced for it and for
/// the content inside it, and the focusability of the element and of its descendants. The
/// scroll geometry itself — how much content there is against how much of it is shown — is
/// not part of what the audit is given: when the layout did not run, the rule says so instead
/// of passing the region.
fn check_scrollable_region_focusable(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let candidates: Vec<usize> = view.visible_elements(|el| {
        !matches!(tag_of(doc, el).as_str(), "select" | "textarea") && could_scroll(&view, el)
    });
    if candidates.is_empty() {
        return Outcome::NotApplicable;
    }
    let rects: HashMap<usize, ElementRect> = view.rects.iter().map(|r| (r.el_idx, *r)).collect();
    let mut violations = Vec::new();
    let mut reviews = Vec::new();
    for el in candidates {
        match scroll_state(&view, el, &rects) {
            Scroll::NoScroll => {}
            Scroll::Scrolls => {
                let tabbable: Vec<usize> = descendants(doc, el)
                    .into_iter()
                    .filter(|&d| view.focusable(d))
                    .collect();
                if view.focusable(el) || !tabbable.is_empty() {
                    continue;
                }
                let script_focusable: Vec<usize> = descendants(doc, el)
                    .into_iter()
                    .filter(|&d| has_attr(doc, d, "tabindex") && !view.focusable(d))
                    .collect();
                if !script_focusable.is_empty() {
                    reviews.push(node_related(
                        doc,
                        el,
                        "This region scrolls and holds elements that can only be given focus by script; check that the region can be scrolled with the keyboard.",
                        &script_focusable,
                    ));
                } else {
                    violations.push(node(
                        doc,
                        el,
                        "This region scrolls but cannot be reached with the keyboard: it is not focusable and holds nothing focusable.",
                    ));
                }
            }
            Scroll::Unknown => reviews.push(node(
                doc,
                el,
                "The layout did not produce the scroll geometry, so it cannot be told whether this region scrolls.",
            )),
        }
    }
    if !violations.is_empty() {
        verdict(violations)
    } else {
        undecided(reviews)
    }
}
