//! Tree helpers shared by the collectors: parent links, ancestors and descendants, collapsed text,
//! the opening-tag snippet of an element, and the DOM size facts.

use super::elements::MAX_TREE;
use super::sheets::child_elements;
use super::DomFacts;
use crate::a11y::css_path;
use crate::dom::{ChildRef, Document, Element};

/// Snippets are cut to this many characters.
pub(super) const SNIPPET_CHARS: usize = 200;

/// Parent element of every element reached in `order`, indexed by element index. Parents are read from
/// the child links, so they agree with `order`. `None` for the root and for unreached elements.
pub(super) fn parent_map(doc: &Document, order: &[usize]) -> Vec<Option<usize>> {
    let mut parents = vec![None; doc.elements.len()];
    for &idx in order {
        for child in child_elements(doc, idx) {
            if let Some(slot) = parents.get_mut(child) {
                *slot = Some(idx);
            }
        }
    }
    parents
}

/// The nearest ancestor of `idx` (never `idx` itself) whose tag is `tag`.
pub(super) fn ancestor_tagged(
    doc: &Document,
    parents: &[Option<usize>],
    idx: usize,
    tag: &str,
) -> Option<usize> {
    let mut cur = parents.get(idx).copied().flatten();
    let mut steps = 0usize;
    while let Some(p) = cur {
        steps += 1;
        if steps > doc.elements.len() {
            break;
        }
        if doc
            .elements
            .get(p)
            .is_some_and(|el| el.tag_name.eq_ignore_ascii_case(tag))
        {
            return Some(p);
        }
        cur = parents.get(p).copied().flatten();
    }
    None
}

/// Every element strictly inside `idx`, in document order, at most `MAX_TREE` of them.
pub(super) fn descendants(doc: &Document, idx: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut stack: Vec<usize> = child_elements(doc, idx).into_iter().rev().collect();
    while let Some(i) = stack.pop() {
        if out.len() >= MAX_TREE {
            break;
        }
        out.push(i);
        stack.extend(child_elements(doc, i).into_iter().rev());
    }
    out
}

/// The text of an element's subtree with whitespace runs collapsed to one space, cut to `max` characters.
/// Text nodes are read directly, with a space at each element boundary, so inline markup does not join
/// words (`Secret <a>link</a>` reads `Secret link`). Script, style and template content is skipped.
pub(super) fn collapsed_text(doc: &Document, idx: usize, max: usize) -> String {
    enum Item {
        Text(usize),
        Elem(usize),
    }
    let mut raw = String::new();
    let mut stack = vec![Item::Elem(idx)];
    let mut visited = 0usize;
    while let Some(item) = stack.pop() {
        visited += 1;
        if visited > MAX_TREE {
            break;
        }
        match item {
            Item::Text(t) => {
                if let Some(node) = doc.nodes.get(t) {
                    raw.push_str(&node.node_value);
                    raw.push(' ');
                }
            }
            Item::Elem(e) => {
                let Some(el) = doc.elements.get(e) else {
                    continue;
                };
                let tag = el.tag_name.to_ascii_lowercase();
                if matches!(tag.as_str(), "script" | "style" | "template") {
                    continue;
                }
                raw.push(' ');
                for child in el.node.children.iter().rev() {
                    stack.push(match child {
                        ChildRef::Element(c) => Item::Elem(*c),
                        ChildRef::Text(t) => Item::Text(*t),
                    });
                }
            }
        }
    }
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

/// The opening tag as written, `<tag name="value" ...>`, with `"` in values escaped as `&quot;`, cut to
/// `SNIPPET_CHARS` characters. Empty when `idx` is not an element.
pub(super) fn snippet(doc: &Document, idx: usize) -> String {
    let Some(el) = doc.elements.get(idx) else {
        return String::new();
    };
    let mut s = format!("<{}", el.tag_name.to_ascii_lowercase());
    for (name, value) in el.attrs() {
        // Enough bytes for the cut below, whatever the attributes hold.
        if s.len() > SNIPPET_CHARS * 4 {
            break;
        }
        s.push_str(&format!(" {name}=\"{}\"", value.replace('"', "&quot;")));
    }
    s.push('>');
    s.chars().take(SNIPPET_CHARS).collect()
}

/// True for an `<a>` with an `href`.
pub(super) fn is_link(el: &Element) -> bool {
    el.tag_name.eq_ignore_ascii_case("a") && el.attr("href").is_some()
}

/// Element counts of the tree. `order` is `elements::tree_order`; `html` counts as depth 1.
pub(super) fn dom_facts(doc: &Document, order: &[usize], parents: &[Option<usize>]) -> DomFacts {
    let mut facts = DomFacts::default();
    let body = order
        .iter()
        .copied()
        .find(|&i| doc.elements[i].tag_name.eq_ignore_ascii_case("body"));
    let n = doc.elements.len();
    let mut depth = vec![0usize; n];
    let mut in_body = vec![false; n];
    for &idx in order {
        // Parents precede their children in `order`, so their depth and body flag are already set.
        let parent = parents.get(idx).copied().flatten();
        let d = parent.map_or(1, |p| depth[p] + 1);
        depth[idx] = d;
        let inside = parent.is_some_and(|p| Some(p) == body || in_body[p]);
        in_body[idx] = inside;
        if inside {
            facts.total_body_elements += 1;
        }
        if d > facts.max_depth {
            facts.max_depth = d;
            facts.max_depth_selector = Some(css_path(doc, idx));
        }
        let kids = child_elements(doc, idx).len();
        if kids > facts.max_children {
            facts.max_children = kids;
            facts.max_children_selector = Some(css_path(doc, idx));
        }
    }
    facts
}
