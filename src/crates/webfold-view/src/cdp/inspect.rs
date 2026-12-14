//! Inspection domains built on the `a11y` and `css` modules: `Accessibility.*`, `CSS.*`,
//! `DOMSnapshot.captureSnapshot` and `webfold.auditAccessibility`.
//!
//! Every method works on a clone of the page's current document and a stylesheet built with
//! [`Stylesheet::with_media`] from the page's *emulated* medium (`Emulation.setEmulatedMedia`,
//! viewport size), so the emulated colour scheme / print medium reaches the cascade here exactly
//! as it reaches layout and screenshots (`emulation::with_media_applied`).
//!
//! Interaction state: `:hover`, `:active` and `:focus` follow the page's real pointer and focus
//! (`Input.*`, `DOM.focus`), plus whatever `CSS.forcePseudoState` forced.

use super::*;
use crate::a11y::{
    audit_all, audit_rules, query_ax_tree, rule_catalog, AxNode, AxValue, NameSource,
    ViewportParams, ROOT_ID,
};
use crate::css::{
    collect_stylesheet, computed_style_with_state, selector_matches_with, ua_stylesheet, AttrOp,
    Combinator, Compound, MatchState, PseudoClass, Rule, Selector, StateSet, Stylesheet,
};
use crate::dom::{ChildRef, Document};
use std::collections::HashMap;

type Err = (i64, String);
type R = Result<Value, Err>;

fn bad(msg: &str) -> Err {
    (-32602, msg.to_string())
}

/// A page's document and the cascade inputs every method here needs.
struct Snap {
    doc: Document,
    sheet: Stylesheet,
    viewport: (i64, i64),
}

async fn snapshot(session: &mut Session, id: u64) -> Result<Snap, Err> {
    let (vw, vh) = viewport_size(session, id);
    let media = session.page_state(id).emu.media_features(vw, vh);
    let doc = session
        .engine
        .lock()
        .await
        .with_document(id, Clone::clone)
        .ok_or((-32000, "no document".to_string()))?;
    let sheet = collect_stylesheet(&doc).with_media(media);
    Ok(Snap {
        doc,
        sheet,
        viewport: (vw, vh),
    })
}

fn chain(doc: &Document, idx: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut cur = Some(idx);
    while let Some(i) = cur {
        if out.len() > doc.elements.len() {
            break;
        }
        out.push(i);
        cur = doc.elements.get(i).and_then(|e| e.node.parent);
    }
    out
}

/// The interaction states `idx` is in right now: real pointer/focus plus forced pseudo-classes.
async fn live_states(session: &mut Session, id: u64, doc: &Document, idx: usize) -> StateSet {
    let focused = session.engine.lock().await.focused_element(id);
    let st = session.page_state(id);
    let mut s = st.forced_pseudo.get(&idx).copied().unwrap_or_default();
    if st.hover.is_some_and(|h| chain(doc, h).contains(&idx)) {
        s.hover = true;
    }
    if st
        .press_target
        .is_some_and(|h| chain(doc, h).contains(&idx))
    {
        s.active = true;
    }
    if focused == Some(idx) {
        s.focus = true;
    }
    s
}

// ───────────────────────────────── Accessibility ─────────────────────────────────

fn ax_value(v: &AxValue) -> Value {
    match v {
        AxValue::Bool(b) => json!({"type": "boolean", "value": b}),
        AxValue::Int(i) => json!({"type": "integer", "value": i}),
        AxValue::Num(n) => json!({"type": "number", "value": n}),
        AxValue::Token(t) => json!({"type": "token", "value": t}),
        AxValue::Str(s) => json!({"type": "string", "value": s}),
    }
}

fn name_source(src: NameSource) -> Option<&'static str> {
    match src {
        NameSource::None => None,
        NameSource::LabelledBy | NameSource::RelatedElement => Some("relatedElement"),
        NameSource::AriaLabel | NameSource::NativeAttribute | NameSource::Title => {
            Some("attribute")
        }
        NameSource::Contents => Some("contents"),
        NameSource::Placeholder => Some("placeholder"),
    }
}

fn ax_json(session: &mut Session, page: u64, n: &AxNode) -> Value {
    let mut o = serde_json::Map::new();
    o.insert("nodeId".into(), json!(n.id));
    o.insert("ignored".into(), json!(n.ignored));
    if n.ignored {
        let reasons: Vec<Value> = n
            .ignored_reasons
            .iter()
            .map(|r| json!({"name": r, "value": {"type": "boolean", "value": true}}))
            .collect();
        o.insert("ignoredReasons".into(), Value::Array(reasons));
    }
    o.insert("role".into(), json!({"type": "role", "value": n.role}));
    let mut name = json!({"type": "computedString", "value": n.name});
    if let Some(src) = name_source(n.name_source) {
        name["sources"] =
            json!([{"type": src, "value": {"type": "computedString", "value": n.name}}]);
    }
    o.insert("name".into(), name);
    if !n.description.is_empty() {
        o.insert(
            "description".into(),
            json!({"type": "computedString", "value": n.description}),
        );
    }
    if let Some(v) = &n.value {
        o.insert("value".into(), json!({"type": "string", "value": v}));
    }
    let props: Vec<Value> = n
        .properties
        .iter()
        .map(|p| json!({"name": p.name, "value": ax_value(&p.value)}))
        .collect();
    o.insert("properties".into(), Value::Array(props));
    if let Some(p) = &n.parent_id {
        o.insert("parentId".into(), json!(p));
    }
    o.insert("childIds".into(), json!(n.children));
    if let Some(el) = n.el_idx {
        let backend = session.nodes.id_for(page, NodeRef::Element(el));
        o.insert("backendDOMNodeId".into(), json!(backend));
    } else if let Some(t) =
        n.id.strip_prefix("ax:t")
            .and_then(|t| t.parse::<usize>().ok())
    {
        let backend = session.nodes.id_for(page, NodeRef::Text(t));
        o.insert("backendDOMNodeId".into(), json!(backend));
    } else if n.id == ROOT_ID {
        // the RootWebArea stands for the document node
        let backend = session.nodes.id_for(page, NodeRef::Document);
        o.insert("backendDOMNodeId".into(), json!(backend));
    }
    o.insert("frameId".into(), json!(page.to_string()));
    Value::Object(o)
}

/// The AX id of a DOM node.
fn ax_id(node: NodeRef) -> String {
    match node {
        NodeRef::Document => ROOT_ID.to_string(),
        NodeRef::Element(i) => format!("ax:{i}"),
        NodeRef::Text(t) => format!("ax:t{t}"),
    }
}

async fn ax_tree_of(session: &mut Session, page: u64) -> Result<Vec<AxNode>, Err> {
    let snap = snapshot(session, page).await?;
    Ok(crate::a11y::ax_tree(&snap.doc, &snap.sheet))
}

pub(super) fn accessibility_enable(session: &mut Session, enable: bool) -> R {
    if enable {
        session.enabled_domains.mark("Accessibility".into());
    }
    Ok(empty())
}

pub(super) async fn ax_get_full_tree(session: &mut Session, params: &Value) -> R {
    let mut page = target_id(session)?;
    // a child frame is a page of its own
    if let Some(frame) = params["frameId"]
        .as_str()
        .and_then(|f| f.parse::<u64>().ok())
    {
        if session
            .engine
            .lock()
            .await
            .frame_subtree(page)
            .contains(&frame)
        {
            page = frame;
        } else {
            return Err(bad("Frame with the given id was not found."));
        }
    }
    let snap = snapshot(session, page).await?;
    let tree = crate::a11y::ax_tree(&snap.doc, &snap.sheet);
    let iframes: std::collections::HashSet<usize> = snap
        .doc
        .elements
        .iter()
        .enumerate()
        .filter(|(_, e)| e.tag_name.eq_ignore_ascii_case("iframe"))
        .map(|(i, _)| i)
        .collect();
    // Chrome leaves out what is not rendered (`<head>`, `display: none`) and everything below it
    let tree: Vec<AxNode> = {
        let mut dropped: std::collections::HashSet<String> = std::collections::HashSet::new();
        tree.into_iter()
            .filter(|n| {
                let gone = n.parent_id.as_ref().is_some_and(|p| dropped.contains(p))
                    || n.ignored_reasons.contains(&"notRendered");
                if gone {
                    dropped.insert(n.id.clone());
                }
                !gone
            })
            .collect()
    };
    let depth_of: HashMap<&str, usize> = {
        let by_id: HashMap<&str, &AxNode> = tree.iter().map(|n| (n.id.as_str(), n)).collect();
        tree.iter()
            .map(|n| {
                let mut d = 0;
                let mut cur = n.parent_id.as_deref();
                while let Some(p) = cur {
                    d += 1;
                    cur = by_id.get(p).and_then(|x| x.parent_id.as_deref());
                }
                (n.id.as_str(), d)
            })
            .collect()
    };
    let max = params["depth"].as_i64();
    if max.is_some_and(|d| d < 0) {
        return Err(bad("depth must not be negative"));
    }
    let nodes: Vec<Value> = tree
        .iter()
        .filter(|n| {
            max.is_none_or(|d| depth_of.get(n.id.as_str()).copied().unwrap_or(0) as i64 <= d)
        })
        .map(|n| {
            let mut j = ax_json(session, page, n);
            if n.el_idx.is_some_and(|i| iframes.contains(&i)) && !n.ignored {
                j["role"]["value"] = json!("Iframe");
            }
            j
        })
        .collect();
    Ok(json!({"nodes": nodes}))
}

pub(super) async fn ax_get_root(session: &mut Session) -> R {
    let page = target_id(session)?;
    let tree = ax_tree_of(session, page).await?;
    let root = tree
        .first()
        .ok_or((-32000, "No root accessibility node".to_string()))?;
    Ok(json!({"node": ax_json(session, page, root)}))
}

pub(super) async fn ax_get_partial_tree(session: &mut Session, params: &Value) -> R {
    let (page, node) = node_param(session, params)?;
    if Some(page) != target_id(session).ok() {
        return Err((-32000, "Could not find node with given id".to_string()));
    }
    let tree = ax_tree_of(session, page).await?;
    let by_id: HashMap<&str, &AxNode> = tree.iter().map(|n| (n.id.as_str(), n)).collect();
    let me = by_id.get(ax_id(node).as_str()).copied().ok_or((
        -32000,
        "No accessibility node for the given DOM node".to_string(),
    ))?;
    let mut picked: Vec<&AxNode> = vec![me];
    if params["fetchRelatives"].as_bool().unwrap_or(true) {
        // ancestors, siblings and children, as DevTools shows them
        let mut cur = me.parent_id.as_deref();
        while let Some(p) = cur {
            let Some(parent) = by_id.get(p).copied() else {
                break;
            };
            picked.push(parent);
            if cur == me.parent_id.as_deref() {
                picked.extend(
                    parent
                        .children
                        .iter()
                        .filter(|c| **c != me.id)
                        .filter_map(|c| by_id.get(c.as_str()).copied()),
                );
            }
            cur = parent.parent_id.as_deref();
        }
        picked.extend(
            me.children
                .iter()
                .filter_map(|c| by_id.get(c.as_str()).copied()),
        );
    }
    let nodes: Vec<Value> = picked.iter().map(|n| ax_json(session, page, n)).collect();
    Ok(json!({"nodes": nodes}))
}

pub(super) async fn ax_query_tree(session: &mut Session, params: &Value) -> R {
    let (page, node) = node_param(session, params)?;
    if Some(page) != target_id(session).ok() {
        return Err((-32000, "Could not find node with given id".to_string()));
    }
    let tree = ax_tree_of(session, page).await?;
    // scope: the node and everything below it in the accessibility tree
    let mut scope: Vec<String> = vec![ax_id(node)];
    let mut i = 0;
    while i < scope.len() {
        if let Some(n) = tree.iter().find(|n| n.id == scope[i]) {
            scope.extend(n.children.iter().cloned());
        }
        i += 1;
    }
    let scoped: Vec<AxNode> = tree
        .iter()
        .filter(|n| scope.contains(&n.id))
        .cloned()
        .collect();
    let hits = query_ax_tree(
        &scoped,
        params["accessibleName"].as_str(),
        params["role"].as_str(),
    );
    let nodes: Vec<Value> = hits.iter().map(|n| ax_json(session, page, n)).collect();
    Ok(json!({"nodes": nodes}))
}

// ──────────────────────────────────── CSS ────────────────────────────────────

pub(super) fn css_enable(session: &mut Session, enable: bool) -> R {
    if enable {
        session.enabled_domains.mark("CSS".into());
    }
    Ok(empty())
}

fn nth_text(a: i64, b: i64) -> String {
    match (a, b) {
        (0, b) => b.to_string(),
        (a, 0) => format!("{a}n"),
        (a, b) => format!("{a}n{b:+}"),
    }
}

fn list_text(list: &[Selector]) -> String {
    list.iter()
        .map(selector_text)
        .collect::<Vec<_>>()
        .join(", ")
}

fn pseudo_text(p: &PseudoClass) -> String {
    use PseudoClass as P;
    match p {
        P::Hover => ":hover".into(),
        P::Active => ":active".into(),
        P::Focus => ":focus".into(),
        P::FocusVisible => ":focus-visible".into(),
        P::FocusWithin => ":focus-within".into(),
        P::Checked => ":checked".into(),
        P::Disabled => ":disabled".into(),
        P::Enabled => ":enabled".into(),
        P::Required => ":required".into(),
        P::Optional => ":optional".into(),
        P::AnyLink => ":any-link".into(),
        P::Visited => ":visited".into(),
        P::FirstChild => ":first-child".into(),
        P::LastChild => ":last-child".into(),
        P::OnlyChild => ":only-child".into(),
        P::FirstOfType => ":first-of-type".into(),
        P::LastOfType => ":last-of-type".into(),
        P::OnlyOfType => ":only-of-type".into(),
        P::NthChild(n) => format!(":nth-child({})", nth_text(n.a, n.b)),
        P::NthLastChild(n) => format!(":nth-last-child({})", nth_text(n.a, n.b)),
        P::NthOfType(n) => format!(":nth-of-type({})", nth_text(n.a, n.b)),
        P::NthLastOfType(n) => format!(":nth-last-of-type({})", nth_text(n.a, n.b)),
        P::Empty => ":empty".into(),
        P::Root => ":root".into(),
        P::Not(l) => format!(":not({})", list_text(l)),
        P::Is(l) => format!(":is({})", list_text(l)),
        P::Where(l) => format!(":where({})", list_text(l)),
        P::Has(l) => format!(
            ":has({})",
            l.iter()
                .map(|(c, s)| {
                    let lead = match c {
                        Combinator::Child => "> ",
                        Combinator::NextSibling => "+ ",
                        Combinator::SubsequentSibling => "~ ",
                        Combinator::Descendant => "",
                    };
                    format!("{lead}{}", selector_text(s))
                })
                .collect::<Vec<_>>()
                .join(", ")
        ),
        P::NthChildOf(n, l, last) => format!(
            ":nth-{}child({} of {})",
            if *last { "last-" } else { "" },
            nth_text(n.a, n.b),
            list_text(l)
        ),
        P::Scope => ":scope".into(),
        P::Target => ":target".into(),
        P::Defined => ":defined".into(),
        P::ReadOnly => ":read-only".into(),
        P::ReadWrite => ":read-write".into(),
        P::PlaceholderShown => ":placeholder-shown".into(),
        P::Default => ":default".into(),
        P::Indeterminate => ":indeterminate".into(),
        P::Never => ":target".into(),
    }
}

fn compound_text(c: &Compound) -> String {
    let mut s = String::new();
    match (&c.type_name, c.universal) {
        (Some(t), _) => s.push_str(t),
        (None, true) => s.push('*'),
        (None, false) => {}
    }
    if let Some(id) = &c.id {
        s.push('#');
        s.push_str(id);
    }
    for cl in &c.classes {
        s.push('.');
        s.push_str(cl);
    }
    for a in &c.attrs {
        let op = match a.op {
            AttrOp::Exists => "",
            AttrOp::Equals => "=",
            AttrOp::Includes => "~=",
            AttrOp::DashMatch => "|=",
            AttrOp::Prefix => "^=",
            AttrOp::Suffix => "$=",
            AttrOp::Substring => "*=",
        };
        if a.op == AttrOp::Exists {
            s.push_str(&format!("[{}]", a.name));
        } else {
            let flag = if a.case_insensitive { " i" } else { "" };
            s.push_str(&format!("[{}{op}\"{}\"{flag}]", a.name, a.value));
        }
    }
    for p in &c.pseudos {
        s.push_str(&pseudo_text(p));
    }
    s
}

/// A selector as source text (the parsed form has no spelling of its own).
pub(super) fn selector_text(sel: &Selector) -> String {
    let mut s = String::new();
    for (i, c) in sel.compounds.iter().enumerate() {
        if i > 0 {
            s.push_str(match sel.combinators.get(i - 1) {
                Some(Combinator::Child) => " > ",
                Some(Combinator::NextSibling) => " + ",
                Some(Combinator::SubsequentSibling) => " ~ ",
                _ => " ",
            });
        }
        s.push_str(&compound_text(c));
    }
    s
}

fn props_json(decls: &[(String, String)], important: &[bool]) -> Value {
    Value::Array(
        decls
            .iter()
            .enumerate()
            .map(|(i, (n, v))| {
                json!({
                    "name": n,
                    "value": v,
                    "important": important.get(i).copied().unwrap_or(false),
                })
            })
            .collect(),
    )
}

fn rule_matches(
    doc: &Document,
    idx: usize,
    rule: &Rule,
    sheet: &Stylesheet,
    ms: &MatchState,
) -> Vec<usize> {
    if !rule.media.iter().all(|m| m.matches(&sheet.media)) {
        return Vec::new();
    }
    rule.selectors
        .iter()
        .enumerate()
        .filter(|(_, s)| selector_matches_with(doc, idx, s, ms))
        .map(|(i, _)| i)
        .collect()
}

fn matched_rules(doc: &Document, idx: usize, sheet: &Stylesheet, ms: &MatchState) -> Vec<Value> {
    let mut out = Vec::new();
    for (origin, s) in [("user-agent", ua_stylesheet()), ("regular", sheet)] {
        for rule in &s.rules {
            let hits = rule_matches(doc, idx, rule, sheet, ms);
            if hits.is_empty() {
                continue;
            }
            let selectors: Vec<Value> = rule
                .selectors
                .iter()
                .map(|s| json!({"text": selector_text(s)}))
                .collect();
            out.push(json!({
                "rule": {
                    "selectorList": {"selectors": selectors, "text": list_text(&rule.selectors)},
                    "origin": origin,
                    "style": {
                        "cssProperties": props_json(&rule.declarations, &rule.important),
                        "shorthandEntries": [],
                    },
                },
                "matchingSelectors": hits,
            }));
        }
    }
    out
}

pub(super) async fn css_get_computed_style(session: &mut Session, params: &Value) -> R {
    let (page, idx) = element_param(session, params)?;
    let snap = snapshot(session, page).await?;
    let states = live_states(session, page, &snap.doc, idx).await;
    let cs = computed_style_with_state(&snap.doc, &snap.sheet, idx, states);
    let list: Vec<Value> = crate::css::initial::complete(&cs)
        .iter()
        .map(|(k, v)| json!({"name": k, "value": v}))
        .collect();
    Ok(json!({"computedStyle": list, "extraFields": {"isAppearanceBase": false}}))
}

pub(super) async fn css_get_matched_styles(session: &mut Session, params: &Value) -> R {
    let (page, idx) = element_param(session, params)?;
    let snap = snapshot(session, page).await?;
    let states = live_states(session, page, &snap.doc, idx).await;
    let ms = MatchState::forced(idx, states);
    let mut out = serde_json::Map::new();
    let inline = snap
        .doc
        .elements
        .get(idx)
        .and_then(|e| e.attr("style"))
        .map(crate::css::parse_declaration_block)
        .unwrap_or_default();
    if !inline.is_empty() {
        let props: Vec<Value> = inline
            .iter()
            .map(|(n, v, imp)| json!({"name": n, "value": v, "important": imp}))
            .collect();
        out.insert(
            "inlineStyle".into(),
            json!({"cssProperties": props, "shorthandEntries": []}),
        );
    }
    out.insert(
        "matchedCSSRules".into(),
        Value::Array(matched_rules(&snap.doc, idx, &snap.sheet, &ms)),
    );
    // Not modelled: rules inherited from ancestors, pseudo-element rules, keyframes.
    out.insert("inherited".into(), json!([]));
    out.insert("pseudoElements".into(), json!([]));
    out.insert("cssKeyframesRules".into(), json!([]));
    Ok(Value::Object(out))
}

pub(super) async fn css_force_pseudo_state(session: &mut Session, params: &Value) -> R {
    let (page, idx) = element_param(session, params)?;
    let names = params["forcedPseudoClasses"]
        .as_array()
        .ok_or_else(|| bad("missing forcedPseudoClasses"))?;
    let mut set = StateSet::NONE;
    for n in names {
        match n.as_str().unwrap_or("") {
            "hover" => set.hover = true,
            "active" => set.active = true,
            "focus" => set.focus = true,
            "focus-visible" => set.focus_visible = true,
            p @ ("focus-within" | "target" | "visited") => {
                return Err(bad(&format!(
                    "Pseudo class '{p}' is valid in CDP but webfold cannot force it"
                )))
            }
            other => return Err(bad(&format!("Invalid pseudo class: {other}"))),
        }
    }
    let forced = &mut session.page_state(page).forced_pseudo;
    if set.is_none() {
        forced.remove(&idx);
    } else {
        forced.insert(idx, set);
    }
    Ok(empty())
}

fn family_name(f: crate::render::Family) -> &'static str {
    match f {
        crate::render::Family::Sans => "webfold-sans",
        crate::render::Family::Serif => "webfold-serif",
        crate::render::Family::Mono => "webfold-mono",
    }
}

pub(super) async fn css_get_platform_fonts(session: &mut Session, params: &Value) -> R {
    let (page, idx) = element_param(session, params)?;
    let snap = snapshot(session, page).await?;
    let book = crate::render::FontBook::bundled()
        .ok_or((-32000, "No fonts are bundled in this build".to_string()))?;
    let cs = computed_style_with_state(&snap.doc, &snap.sheet, idx, StateSet::NONE);
    let glyphs: usize = snap.doc.elements.get(idx).map_or(0, |e| {
        e.node
            .children
            .iter()
            .filter_map(|c| match c {
                ChildRef::Text(t) => snap.doc.nodes.get(*t),
                ChildRef::Element(_) => None,
            })
            .map(|n| crate::render::FontBook::glyph_chars(&n.node_value).count())
            .sum()
    });
    if glyphs == 0 {
        return Ok(json!({"fonts": []}));
    }
    let italic = cs
        .get("font-style")
        .is_some_and(|s| s.contains("italic") || s.contains("oblique"));
    let weight = cs.font_weight().min(1000) as u16;
    let face_id = book.resolve(cs.get("font-family").unwrap_or(""), weight, italic);
    let face = book
        .face(face_id)
        .ok_or((-32000, "No matching font face".to_string()))?;
    let style = match (face.bold, face.italic) {
        (false, false) => "regular",
        (true, false) => "bold",
        (false, true) => "italic",
        (true, true) => "bolditalic",
    };
    let family = family_name(face.family);
    Ok(json!({"fonts": [{
        "familyName": family,
        "postScriptName": format!("{family}-{style}"),
        "isCustomFont": false,
        "glyphCount": glyphs,
    }]}))
}

// ─────────────────────────────────── DOMSnapshot ───────────────────────────────────

struct Strings {
    list: Vec<String>,
    index: HashMap<String, usize>,
}

impl Strings {
    fn at(&mut self, s: &str) -> usize {
        if let Some(i) = self.index.get(s) {
            return *i;
        }
        let i = self.list.len();
        self.list.push(s.to_string());
        self.index.insert(s.to_string(), i);
        i
    }
}

fn is_clickable(doc: &Document, idx: usize) -> bool {
    let Some(e) = doc.elements.get(idx) else {
        return false;
    };
    let tag = e.tag_name.to_ascii_lowercase();
    e.attr("onclick").is_some()
        || (tag == "a" && e.attr("href").is_some())
        || matches!(tag.as_str(), "button" | "select" | "textarea" | "summary")
        || (tag == "input"
            && !e
                .attr("type")
                .is_some_and(|t| t.eq_ignore_ascii_case("hidden")))
}

pub(super) async fn dom_snapshot_capture(session: &mut Session, params: &Value) -> R {
    let page = target_id(session)?;
    let wanted: Vec<String> = params["computedStyles"]
        .as_array()
        .ok_or_else(|| bad("missing computedStyles"))?
        .iter()
        .filter_map(|v| v.as_str().map(ToString::to_string))
        .collect();
    let snap = snapshot(session, page).await?;
    let v = view(session, page).await?;
    let url = session_url(session, page).await;
    let doc = &snap.doc;
    let styles = crate::css::StyleResolver::new(doc, &snap.sheet);
    let mut strings = Strings {
        list: Vec::new(),
        index: HashMap::new(),
    };

    // pre-order walk: (node, parent index in this list)
    let mut order: Vec<(NodeRef, i64)> = vec![(NodeRef::Document, -1)];
    let mut stack: Vec<(NodeRef, i64)> = doc
        .document_element
        .map(|r| (NodeRef::Element(r), 0))
        .into_iter()
        .collect();
    while let Some((node, parent)) = stack.pop() {
        let me = order.len() as i64;
        order.push((node, parent));
        if let NodeRef::Element(i) = node {
            if let Some(e) = doc.elements.get(i) {
                for c in e.node.children.iter().rev() {
                    stack.push((
                        match c {
                            ChildRef::Element(x) => NodeRef::Element(*x),
                            ChildRef::Text(t) => NodeRef::Text(*t),
                        },
                        me,
                    ));
                }
            }
        }
    }

    let mut parent_index = Vec::new();
    let mut node_type = Vec::new();
    let mut node_name = Vec::new();
    let mut node_value = Vec::new();
    let mut backend = Vec::new();
    let mut attributes = Vec::new();
    let (mut clickable, mut checked, mut selected) = (Vec::new(), Vec::new(), Vec::new());
    let (mut text_idx, mut text_val) = (Vec::new(), Vec::new());
    let (mut input_idx, mut input_val) = (Vec::new(), Vec::new());
    let (mut l_node, mut l_styles, mut l_bounds, mut l_text) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());

    for (n, (node, parent)) in order.iter().enumerate() {
        parent_index.push(*parent);
        backend.push(session.nodes.id_for(page, *node));
        match node {
            NodeRef::Document => {
                node_type.push(9);
                node_name.push(strings.at("#document") as i64);
                node_value.push(-1);
                attributes.push(json!([]));
            }
            NodeRef::Text(t) => {
                let text = doc
                    .nodes
                    .get(*t)
                    .map(|x| x.node_value.as_str())
                    .unwrap_or("");
                node_type.push(3);
                node_name.push(strings.at("#text") as i64);
                let s = strings.at(text) as i64;
                node_value.push(s);
                attributes.push(json!([]));
                text_idx.push(n);
                text_val.push(s);
            }
            NodeRef::Element(i) => {
                let Some(e) = doc.elements.get(*i) else {
                    // unreachable for a walk of this document; keep the arrays aligned anyway
                    node_type.push(1);
                    node_name.push(-1);
                    node_value.push(-1);
                    attributes.push(json!([]));
                    continue;
                };
                let tag = e.tag_name.to_ascii_lowercase();
                node_type.push(1);
                node_name.push(strings.at(&e.tag_name.to_ascii_uppercase()) as i64);
                node_value.push(-1);
                let mut attrs = Vec::new();
                for (k, val) in e.attrs() {
                    attrs.push(strings.at(k));
                    attrs.push(strings.at(val));
                }
                attributes.push(json!(attrs));
                if is_clickable(doc, *i) {
                    clickable.push(n);
                }
                if matches!(tag.as_str(), "input" | "textarea") {
                    let val = if tag == "textarea" {
                        doc.inner_text(*i)
                    } else {
                        e.attr("value").unwrap_or("").to_string()
                    };
                    input_idx.push(n);
                    input_val.push(strings.at(&val));
                }
                if e.attr("checked").is_some() && tag == "input" {
                    checked.push(n);
                }
                if e.attr("selected").is_some() && tag == "option" {
                    selected.push(n);
                }
                // Layout: only elements that own a box. `display:none` and `hidden` subtrees do
                // not; `visibility:hidden` ones do (they occupy space), as in Chrome.
                if let Some(r) = v.rect(*i) {
                    if generates_box(doc, *i) {
                        // computed values (colors as `rgb(r, g, b)`, initial values filled in), as Chrome reports them
                        let full = crate::css::initial::complete(&styles.style(*i));
                        let vals: Vec<usize> = wanted
                            .iter()
                            .map(|p| {
                                strings.at(full
                                    .iter()
                                    .find(|(k, _)| k.as_str() == p.as_str())
                                    .map_or("", |(_, v)| v.as_str()))
                            })
                            .collect();
                        l_node.push(n);
                        l_styles.push(json!(vals));
                        l_bounds.push(json!([r.x, r.y, r.w, r.h]));
                        l_text.push(-1);
                    }
                }
            }
        }
    }

    let root_lang = doc
        .document_element
        .and_then(|r| doc.elements.get(r))
        .and_then(|e| e.attr("lang"))
        .unwrap_or("")
        .to_string();
    let document = json!({
        "documentURL": strings.at(&url),
        "baseURL": strings.at(&doc.base_uri),
        "contentLanguage": strings.at(&root_lang),
        "encodingName": strings.at("UTF-8"),
        "publicId": strings.at(""),
        "systemId": strings.at(""),
        "frameId": strings.at(&page.to_string()),
        "nodes": {
            "parentIndex": parent_index,
            "nodeType": node_type,
            "nodeName": node_name,
            "nodeValue": node_value,
            "backendNodeId": backend,
            "attributes": attributes,
            "textValue": {"index": text_idx, "value": text_val},
            "inputValue": {"index": input_idx, "value": input_val},
            "inputChecked": {"index": checked},
            "optionSelected": {"index": selected},
            "isClickable": {"index": clickable},
            "contentDocumentIndex": {"index": []},
            "pseudoType": {"index": [], "value": []},
            "pseudoIdentifier": {"index": [], "value": []},
            "shadowRootType": {"index": [], "value": []},
            "currentSourceURL": {"index": [], "value": []},
            "originURL": {"index": [], "value": []},
        },
        "layout": {
            "nodeIndex": l_node,
            "styles": l_styles,
            "bounds": l_bounds,
            "text": l_text,
            "stackingContexts": {"index": []},
        },
        "textBoxes": {"layoutIndex": [], "bounds": [], "start": [], "length": []},
        "scrollOffsetX": v.scroll_x,
        "scrollOffsetY": v.scroll_y,
        "contentWidth": v.content.0,
        "contentHeight": v.content.1,
    });
    Ok(json!({"documents": [document], "strings": strings.list}))
}

// ─────────────────────────────────── webfold.* ───────────────────────────────────

/// `webfold.auditAccessibility {rules?: [id]}`: run the WCAG rule set over the page.
pub(super) async fn webfold_audit_accessibility(session: &mut Session, params: &Value) -> R {
    let page = target_id(session)?;
    let snap = snapshot(session, page).await?;
    let vp = ViewportParams::new(snap.viewport.0, snap.viewport.1);
    let findings = match params["rules"].as_array() {
        Some(ids) => {
            let ids: Vec<&str> = ids.iter().filter_map(|v| v.as_str()).collect();
            let known: Vec<&str> = rule_catalog().iter().map(|r| r.id).collect();
            if let Some(unknown) = ids.iter().find(|i| !known.contains(i)) {
                return Err(bad(&format!("Unknown rule: {unknown}")));
            }
            audit_rules(&snap.doc, &snap.sheet, vp, &ids)
        }
        None => audit_all(&snap.doc, &snap.sheet, vp),
    };
    let out: Vec<Value> = findings
        .iter()
        .map(|f| {
            let backend = f
                .el_idx
                .map(|i| session.nodes.id_for(page, NodeRef::Element(i)));
            json!({
                "rule": f.rule,
                "sc": f.sc,
                "level": f.level.as_str(),
                "severity": f.severity.as_str(),
                "confidence": f.confidence.as_str(),
                "selector": f.selector,
                "message": f.message,
                "evidence": f.evidence,
                "backendNodeId": backend,
            })
        })
        .collect();
    let advisory = findings.iter().filter(|f| f.is_advisory()).count();
    Ok(json!({
        "findings": out,
        "summary": {
            "total": findings.len(),
            "deterministic": findings.len() - advisory,
            "advisory": advisory,
            "rulesRun": params["rules"].as_array().map_or(rule_catalog().len(), Vec::len),
        },
    }))
}
