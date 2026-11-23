//! Rules for keyboard and landmark navigation: `accesskeys`, `bypass`, `landmark-one-main`,
//! `skip-link` and `tabindex`.

use super::util::{
    all_elements, attr, has_attr, html_element, leading_int, node, node_related, tag_of, text_of,
    undecided, verdict, View,
};
use crate::css::parse_length_px;
use crate::dom::Document;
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

pub(super) const LANDMARK_ONE_MAIN: RuleDef = RuleDef {
    id: "landmark-one-main",
    impact: "moderate",
    tags: &["cat.semantics", "best-practice"],
    check: check_landmark_one_main,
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
    let doc = cx.doc;
    let Some(html) = html_element(doc) else {
        return Outcome::NotApplicable;
    };
    let has_main = all_elements(doc).into_iter().any(|el| {
        (tag_of(doc, el) == "main" && !has_attr(doc, el, "role"))
            || attr(doc, el, "role").as_deref() == Some("main")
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
