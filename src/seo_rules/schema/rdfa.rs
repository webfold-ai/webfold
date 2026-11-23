//! RDFa Lite (`vocab`, `typeof`, `property`, `resource`, `about`) for the schema rules. Only the
//! schema.org vocabulary is read: a `vocab` of schema.org, or a `schema:` prefix on `typeof` and
//! `property`. Other vocabularies, including Open Graph (`property="og:title"`), are ignored.
//! Items come out JSON-LD shaped, like the microdata items, so the same rules read both.

use super::micro::{bound, count_objects, MAX_NODES};
use super::scan::{attr, attr_value, events, Ev};
use serde_json::{Map, Value};

/// Text kept per property element.
const MAX_TEXT: usize = 4096;

/// The RDFa items of one page.
#[derive(Debug, Default)]
pub struct Rdfa {
    /// Top-level items, bounded like the microdata items.
    pub items: Vec<Value>,
    /// Item objects in `items`, nested ones included.
    pub count: usize,
}

/// Where a property's value goes: the owner item and the property names.
struct Prop {
    names: Vec<String>,
    owner: usize,
    /// Text of the element, read until it closes. `None` when the value is nested or known.
    text: Option<String>,
    nested: bool,
}

struct Frame {
    name: String,
    vocab: Option<String>,
    /// Index into `items` when this element opened a schema.org item.
    scope: Option<usize>,
    /// True for a `typeof` this reader does not read, so its properties belong to no item.
    opaque: bool,
    prop: Option<Prop>,
}

/// Reads the RDFa Lite items of `html`.
pub fn read(html: &str) -> Rdfa {
    let mut items: Vec<Map<String, Value>> = Vec::new();
    let mut top: Vec<Value> = Vec::new();
    let mut stack: Vec<Frame> = Vec::new();
    for e in events(html) {
        match e {
            Ev::Open { name, attrs, void } => {
                let parent_vocab = stack.last().and_then(|f| f.vocab.clone());
                let vocab = attr(&attrs, "vocab").map(str::to_string).or(parent_vocab);
                let schema_vocab = vocab.as_deref().is_some_and(is_schema_vocab);
                let owner = owner_of(&stack);
                let names = property_names(&attrs, schema_vocab);
                let typeof_attr = attr(&attrs, "typeof");
                let resolved = typeof_attr.and_then(|t| schema_type(t, schema_vocab));
                let mut frame = Frame {
                    name: name.clone(),
                    vocab,
                    scope: None,
                    opaque: false,
                    prop: None,
                };
                if let Some(ty) = resolved.filter(|_| items.len() < MAX_NODES) {
                    let mut m = Map::new();
                    m.insert(
                        "@type".into(),
                        Value::String(format!("https://schema.org/{ty}")),
                    );
                    if let Some(id) = attr(&attrs, "resource").or(attr(&attrs, "about")) {
                        if !id.is_empty() {
                            m.insert("@id".into(), Value::String(id.to_string()));
                        }
                    }
                    items.push(m);
                    frame.scope = Some(items.len() - 1);
                    if let (false, Some(owner)) = (names.is_empty(), owner) {
                        frame.prop = Some(Prop {
                            names,
                            owner,
                            text: None,
                            nested: true,
                        });
                    }
                } else if typeof_attr.is_some() {
                    frame.opaque = true;
                } else if let (false, Some(owner)) = (names.is_empty(), owner) {
                    let value = attr(&attrs, "content")
                        .map(str::to_string)
                        .or_else(|| attr_value(&name, &attrs));
                    match value {
                        Some(v) if !v.is_empty() => {
                            for n in &names {
                                add(&mut items[owner], n, Value::String(v.clone()));
                            }
                        }
                        Some(_) => {}
                        None => {
                            frame.prop = Some(Prop {
                                names,
                                owner,
                                text: Some(String::new()),
                                nested: false,
                            });
                        }
                    }
                }
                stack.push(frame);
                if void {
                    if let Some(f) = stack.pop() {
                        close(f, &mut items, &mut top);
                    }
                }
            }
            Ev::Text(t) => {
                for f in stack.iter_mut() {
                    if let Some(Prop {
                        text: Some(buf), ..
                    }) = f.prop.as_mut()
                    {
                        if buf.len() < MAX_TEXT {
                            buf.push_str(&t);
                        }
                    }
                }
            }
            Ev::Close(name) => {
                if let Some(pos) = stack.iter().rposition(|f| f.name == name) {
                    while stack.len() > pos {
                        if let Some(f) = stack.pop() {
                            close(f, &mut items, &mut top);
                        }
                    }
                }
            }
        }
    }
    while let Some(f) = stack.pop() {
        close(f, &mut items, &mut top);
    }
    let mut budget = MAX_NODES;
    let items: Vec<Value> = top
        .into_iter()
        .filter_map(|v| bound(v, 1, &mut budget))
        .collect();
    let count = items.iter().map(count_objects).sum();
    Rdfa { items, count }
}

/// The nearest open schema.org item, when properties in this position belong to one.
fn owner_of(stack: &[Frame]) -> Option<usize> {
    for f in stack.iter().rev() {
        if f.opaque {
            return None;
        }
        if let Some(s) = f.scope {
            return Some(s);
        }
    }
    None
}

/// The schema.org property names an element declares, without prefix. Other vocabularies are
/// dropped.
fn property_names(attrs: &[(String, String)], schema_vocab: bool) -> Vec<String> {
    attr(attrs, "property")
        .map(|p| {
            p.split_whitespace()
                .filter_map(|tok| {
                    if let Some(rest) = tok.strip_prefix("schema:") {
                        Some(rest.to_string())
                    } else if schema_vocab && !tok.contains(':') {
                        Some(tok.to_string())
                    } else {
                        None
                    }
                })
                .filter(|n| !n.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// The schema.org type a `typeof` names, when it is one: the first token, with or without the
/// `schema:` prefix.
fn schema_type(typeof_attr: &str, schema_vocab: bool) -> Option<String> {
    let first = typeof_attr.split_whitespace().next()?;
    if let Some(rest) = first.strip_prefix("schema:") {
        return (!rest.is_empty()).then(|| rest.to_string());
    }
    (schema_vocab && !first.contains(':')).then(|| first.to_string())
}

fn is_schema_vocab(v: &str) -> bool {
    let v = v.trim().to_ascii_lowercase();
    [
        "https://schema.org",
        "http://schema.org",
        "https://www.schema.org",
        "http://www.schema.org",
    ]
    .iter()
    .any(|p| v == *p || v.starts_with(&format!("{p}/")))
}

/// Ends an element: a text property takes its text, a nested item joins its owner, and an item
/// with no owner is a top-level item.
fn close(f: Frame, items: &mut [Map<String, Value>], top: &mut Vec<Value>) {
    let done = f
        .scope
        .and_then(|idx| items.get_mut(idx))
        .map(|m| Value::Object(std::mem::take(m)));
    match f.prop {
        Some(Prop {
            names,
            owner,
            text: Some(t),
            ..
        }) => {
            let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
            if !t.is_empty() {
                for n in &names {
                    add(&mut items[owner], n, Value::String(t.clone()));
                }
            }
        }
        Some(Prop {
            names,
            owner,
            nested: true,
            ..
        }) => {
            if let Some(v) = done {
                for n in &names {
                    add(&mut items[owner], n, v.clone());
                }
            }
        }
        _ => {
            if let Some(v) = done {
                top.push(v);
            }
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typeof_and_properties_with_schema_vocab() {
        let html = r#"<div vocab="https://schema.org/" typeof="Product">
            <span property="name">Widget &amp; Co</span>
            <meta property="sku" content="W-1">
            <div property="offers" typeof="Offer"><span property="price">9.99</span></div>
          </div>"#;
        let r = read(html);
        assert_eq!(r.items.len(), 1);
        let p = &r.items[0];
        assert_eq!(p["@type"], "https://schema.org/Product");
        assert_eq!(p["name"], "Widget & Co");
        assert_eq!(p["sku"], "W-1");
        assert_eq!(p["offers"]["@type"], "https://schema.org/Offer");
        assert_eq!(p["offers"]["price"], "9.99");
    }

    #[test]
    fn schema_prefix_without_vocab_and_open_graph_ignored() {
        let html = r#"<div prefix="schema: https://schema.org/" typeof="schema:Article">
            <h1 property="schema:headline">Title</h1>
            <meta property="og:title" content="not schema">
          </div>"#;
        let r = read(html);
        assert_eq!(r.items.len(), 1);
        assert_eq!(r.items[0]["@type"], "https://schema.org/Article");
        assert_eq!(r.items[0]["headline"], "Title");
        assert!(r.items[0].get("og:title").is_none());
    }

    #[test]
    fn other_vocabularies_are_not_read() {
        let r = read(
            r#"<div vocab="http://example.com/" typeof="Thing"><b property="name">x</b></div>"#,
        );
        assert!(r.items.is_empty());
        assert_eq!(r.count, 0);
    }

    #[test]
    fn truncated_rdfa_does_not_panic() {
        for html in [
            "<div typeof=",
            "<span property",
            "<div vocab=\"https://schema.org/\" typeof=\"Thing\"",
        ] {
            let _ = read(html);
        }
    }
}
