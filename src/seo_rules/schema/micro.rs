//! Microdata for the schema rules. The items come from the shared reader in
//! `crate::dataset::markup`, bounded here to `MAX_NODES` values and `MAX_DEPTH` levels. This file
//! adds what that reader does not report: `itemref` properties, `itemprop` outside every item,
//! `itemtype` values that are not schema.org URLs, and `itemscope` with no `itemtype`.

use super::scan::{attr, attr_value, events, tokens, Ev};
use crate::dataset::markup::microdata_items;
use serde_json::{Map, Value};
use std::collections::HashSet;

/// Values (objects, arrays and scalars) kept per page, and elements judged by the fault scan.
pub const MAX_NODES: usize = 2000;
/// Nesting levels kept per page.
pub const MAX_DEPTH: usize = 16;
/// Text kept per element named by an `itemref`.
const MAX_CAPTURE: usize = 4096;

/// Microdata faults on one page, read from the static HTML.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Faults {
    /// Elements with an `itemprop` that are outside every item and are not an `itemref` target.
    pub prop_outside: usize,
    /// `itemtype` values that are not absolute schema.org URLs, as written (clipped).
    pub not_schema_url: Vec<String>,
    /// `itemscope` elements with no `itemtype`.
    pub no_type: usize,
    /// True when the page had more elements than `MAX_NODES`, so some went unjudged.
    pub truncated: bool,
}

/// The microdata of one page.
#[derive(Debug, Default)]
pub struct Micro {
    /// Top-level items, JSON-LD shaped: `@type` is the `itemtype`, `@id` the `itemid`.
    pub items: Vec<Value>,
    /// Item objects in `items`, nested ones included.
    pub count: usize,
    pub faults: Faults,
}

/// One `itemscope` element, as the `itemref` merge reads it.
struct ItemRec {
    ty: Option<String>,
    id: Option<String>,
    refs: Vec<String>,
}

/// The properties of one element that an `itemref` names.
struct Captured {
    id: String,
    names: Vec<String>,
    value: String,
}

/// An element named by an `itemref` whose text is still being read.
struct OpenCapture {
    id: String,
    names: Vec<String>,
    attr_value: Option<String>,
    text: String,
}

struct Frame {
    name: String,
    item: bool,
    capture: Option<OpenCapture>,
}

/// Reads the microdata of `html`.
pub fn read(html: &str) -> Micro {
    let mut budget = MAX_NODES;
    let mut items: Vec<Value> = microdata_items(html)
        .into_iter()
        .filter_map(|v| bound(v, 1, &mut budget))
        .collect();
    let mut scanned = scan(&events(html));
    scanned.faults.truncated |= budget == 0;
    for rec in scanned.items.iter().filter(|r| !r.refs.is_empty()) {
        let props: Vec<(String, String)> = rec
            .refs
            .iter()
            .flat_map(|id| {
                scanned
                    .captured
                    .iter()
                    .filter(move |c| &c.id == id)
                    .flat_map(|c| c.names.iter().map(move |n| (n.clone(), c.value.clone())))
            })
            .collect();
        if props.is_empty() {
            continue;
        }
        for item in items.iter_mut() {
            merge(item, rec, &props, 1);
        }
    }
    let count = items.iter().map(count_objects).sum();
    Micro {
        items,
        count,
        faults: scanned.faults,
    }
}

/// Copies a value within the node and depth bounds. `None` when the bound drops it.
pub(super) fn bound(v: Value, depth: usize, budget: &mut usize) -> Option<Value> {
    if *budget == 0 || depth > MAX_DEPTH {
        return None;
    }
    *budget -= 1;
    Some(match v {
        Value::Object(m) => {
            let mut out = Map::new();
            for (k, c) in m {
                if let Some(c) = bound(c, depth + 1, budget) {
                    out.insert(k, c);
                }
            }
            Value::Object(out)
        }
        Value::Array(a) => Value::Array(
            a.into_iter()
                .filter_map(|c| bound(c, depth + 1, budget))
                .collect(),
        ),
        other => other,
    })
}

pub(super) fn count_objects(v: &Value) -> usize {
    match v {
        Value::Object(m) => 1 + m.values().map(count_objects).sum::<usize>(),
        Value::Array(a) => a.iter().map(count_objects).sum(),
        _ => 0,
    }
}

/// Adds the `itemref` properties to every object whose `@type` and `@id` match the referencing
/// item. Several matches all receive the properties: an ambiguous match can miss a finding but
/// never invents a missing field.
fn merge(v: &mut Value, rec: &ItemRec, props: &[(String, String)], depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    match v {
        Value::Object(m) => {
            let ty = m.get("@type").and_then(Value::as_str);
            let id = m.get("@id").and_then(Value::as_str);
            if ty == rec.ty.as_deref() && id == rec.id.as_deref() {
                for (name, value) in props {
                    add(m, name, Value::String(value.clone()));
                }
            }
            for (k, child) in m.iter_mut() {
                if !k.starts_with('@') {
                    merge(child, rec, props, depth + 1);
                }
            }
        }
        Value::Array(a) => {
            for child in a.iter_mut() {
                merge(child, rec, props, depth + 1);
            }
        }
        _ => {}
    }
}

/// Adds one property value: the first is a scalar, later ones make an array.
fn add(m: &mut Map<String, Value>, name: &str, v: Value) {
    match m.get_mut(name) {
        None => {
            m.insert(name.to_string(), v);
        }
        Some(Value::Array(a)) => a.push(v),
        Some(old) => {
            let first = old.take();
            *old = Value::Array(vec![first, v]);
        }
    }
}

/// Whether an `itemtype` is an absolute schema.org URL.
pub fn is_schema_url(t: &str) -> bool {
    let t = t.to_ascii_lowercase();
    [
        "https://schema.org/",
        "http://schema.org/",
        "https://www.schema.org/",
        "http://www.schema.org/",
    ]
    .iter()
    .any(|p| t.starts_with(p) && t.len() > p.len())
}

/// The fault and `itemref` facts of the markup. Every open element is pushed and popped, even
/// past the bound, so nesting stays right; only the judging stops at the bound.
fn scan(ev: &[Ev]) -> Scanned {
    let mut out = Scanned::default();
    // Every id an `itemref` names: those elements are not judged as properties outside an item.
    let mut refset: HashSet<&str> = HashSet::new();
    for e in ev {
        if let Ev::Open { attrs, .. } = e {
            refset.extend(tokens_ref(attrs));
        }
    }
    let mut judged = 0usize;
    let mut stack: Vec<Frame> = Vec::new();
    for e in ev {
        match e {
            Ev::Open { name, attrs, void } => {
                let itemscope = attrs.iter().any(|(k, _)| k == "itemscope");
                let props = tokens(attrs, "itemprop");
                let id = attr(attrs, "id").filter(|s| !s.is_empty());
                let owned = stack.iter().any(|f| f.item);
                let referenced = id.is_some_and(|i| refset.contains(i));
                if itemscope || !props.is_empty() {
                    judged += 1;
                }
                if judged > MAX_NODES {
                    out.faults.truncated = true;
                } else {
                    if itemscope {
                        judge_itemtype(&mut out, attrs);
                        out.items.push(ItemRec {
                            ty: attr(attrs, "itemtype")
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string),
                            id: attr(attrs, "itemid")
                                .filter(|s| !s.is_empty())
                                .map(str::to_string),
                            refs: tokens_ref(attrs).into_iter().map(str::to_string).collect(),
                        });
                    }
                    if !props.is_empty() && !owned && !referenced {
                        out.faults.prop_outside += 1;
                    }
                }
                let capture = match (referenced, id, props.is_empty()) {
                    (true, Some(id), false) => Some(OpenCapture {
                        id: id.to_string(),
                        names: props,
                        attr_value: attr_value(name, attrs),
                        text: String::new(),
                    }),
                    _ => None,
                };
                if *void {
                    if let Some(cap) = capture {
                        out.captured.push(finish_capture(cap));
                    }
                } else {
                    stack.push(Frame {
                        name: name.clone(),
                        item: itemscope,
                        capture,
                    });
                }
            }
            Ev::Text(t) => {
                for f in stack.iter_mut() {
                    if let Some(cap) = f.capture.as_mut() {
                        if cap.text.len() < MAX_CAPTURE {
                            cap.text.push_str(t);
                        }
                    }
                }
            }
            Ev::Close(name) => {
                // Pop to the nearest open element of this name, as the shared reader does.
                if let Some(pos) = stack.iter().rposition(|f| &f.name == name) {
                    while stack.len() > pos {
                        if let Some(f) = stack.pop() {
                            if let Some(cap) = f.capture {
                                out.captured.push(finish_capture(cap));
                            }
                        }
                    }
                }
            }
        }
    }
    for f in stack.drain(..) {
        if let Some(cap) = f.capture {
            out.captured.push(finish_capture(cap));
        }
    }
    out
}

fn tokens_ref(attrs: &[(String, String)]) -> Vec<&str> {
    attr(attrs, "itemref")
        .map(|v| v.split_whitespace().collect())
        .unwrap_or_default()
}

fn judge_itemtype(out: &mut Scanned, attrs: &[(String, String)]) {
    match attr(attrs, "itemtype")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        None => out.faults.no_type += 1,
        Some(t) => {
            if let Some(bad) = t.split_whitespace().find(|p| !is_schema_url(p)) {
                out.faults.not_schema_url.push(super::graph::clip(bad));
            }
        }
    }
}

fn finish_capture(cap: OpenCapture) -> Captured {
    let value = cap
        .attr_value
        .unwrap_or_else(|| cap.text.split_whitespace().collect::<Vec<_>>().join(" "));
    Captured {
        id: cap.id,
        names: cap.names,
        value,
    }
}

#[derive(Default)]
struct Scanned {
    items: Vec<ItemRec>,
    captured: Vec<Captured>,
    faults: Faults,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn micro(html: &str) -> Micro {
        read(html)
    }

    #[test]
    fn schema_urls() {
        assert!(is_schema_url("https://schema.org/Product"));
        assert!(is_schema_url("http://www.schema.org/Product"));
        assert!(!is_schema_url("Product"));
        assert!(!is_schema_url("https://example.com/Product"));
        assert!(!is_schema_url("https://schema.org/"));
    }

    #[test]
    fn itemprop_outside_any_item_is_a_fault() {
        let m = micro(
            r#"<p itemprop="name">stray</p><div itemscope itemtype="https://schema.org/Thing"><b itemprop="name">ok</b></div>"#,
        );
        assert_eq!(m.faults.prop_outside, 1);
        assert_eq!(m.items.len(), 1);
    }

    #[test]
    fn itemref_target_is_not_outside_and_its_props_join_the_item() {
        let html = r#"<div itemscope itemtype="https://schema.org/Product" itemref="extra"></div>
            <span id="extra" itemprop="name">Widget</span>"#;
        let m = micro(html);
        assert_eq!(m.faults.prop_outside, 0);
        assert_eq!(m.items[0]["name"], "Widget");
    }

    #[test]
    fn itemscope_without_itemtype_and_relative_itemtype() {
        let m = micro(
            r#"<div itemscope><i itemprop="name">a</i></div>
               <div itemscope itemtype="Product"></div>
               <div itemscope itemtype="https://schema.org/Product"></div>"#,
        );
        assert_eq!(m.faults.no_type, 1);
        assert_eq!(m.faults.not_schema_url, vec!["Product".to_string()]);
    }

    #[test]
    fn script_text_is_not_markup() {
        let m = micro(
            r#"<script>var s = '<p itemprop="name">x</p>';</script><div itemscope itemtype="https://schema.org/Thing"></div>"#,
        );
        assert_eq!(m.faults.prop_outside, 0);
    }
}
