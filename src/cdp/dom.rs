//! The DOM domain: the node tree, selectors, search, and layout-backed geometry.

use super::*;
use crate::dom::{ChildRef, Document};

mod geometry;
pub(in crate::cdp) mod selector;

pub(super) use geometry::*;

type Err = (i64, String);

fn no_node() -> Err {
    (-32000, "Could not find node with given id".to_string())
}

fn is_file_input(el: &crate::dom::Element) -> bool {
    el.tag_name.eq_ignore_ascii_case("input")
        && el
            .attr("type")
            .is_some_and(|t| t.eq_ignore_ascii_case("file"))
}

/// The node a request names via `nodeId`, `backendNodeId` or a `node:<id>` `objectId`.
pub(super) fn node_param(session: &Session, params: &Value) -> Result<(u64, NodeRef), Err> {
    let raw = params["nodeId"]
        .as_u64()
        .or_else(|| params["backendNodeId"].as_u64())
        .or_else(|| {
            params["objectId"]
                .as_str()
                .and_then(|o| o.strip_prefix("node:"))
                .and_then(|n| n.parse::<u64>().ok())
        })
        .ok_or((
            -32602,
            "Either nodeId, backendNodeId or objectId must be specified".to_string(),
        ))?;
    session.nodes.resolve(raw).ok_or_else(no_node)
}

/// Like [`node_param`], but the node must be an element of the current page.
pub(super) fn element_param(session: &Session, params: &Value) -> Result<(u64, usize), Err> {
    let (page, node) = node_param(session, params)?;
    match node {
        NodeRef::Element(idx) if Some(page) == target_id(session).ok() => Ok((page, idx)),
        _ => Err(no_node()),
    }
}

async fn clone_document(session: &Session, id: u64) -> Result<Document, Err> {
    session
        .engine
        .lock()
        .await
        .with_document(id, Clone::clone)
        .ok_or((-32000, "no document".to_string()))
}

fn class_name(tag: &str) -> &'static str {
    match tag {
        "a" => "HTMLAnchorElement",
        "body" => "HTMLBodyElement",
        "button" => "HTMLButtonElement",
        "div" => "HTMLDivElement",
        "form" => "HTMLFormElement",
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "HTMLHeadingElement",
        "html" => "HTMLHtmlElement",
        "img" => "HTMLImageElement",
        "input" => "HTMLInputElement",
        "label" => "HTMLLabelElement",
        "li" => "HTMLLIElement",
        "option" => "HTMLOptionElement",
        "p" => "HTMLParagraphElement",
        "select" => "HTMLSelectElement",
        "span" => "HTMLSpanElement",
        "table" => "HTMLTableElement",
        "textarea" => "HTMLTextAreaElement",
        "ul" => "HTMLUListElement",
        _ => "HTMLElement",
    }
}

fn describe(doc: &Document, idx: usize) -> String {
    let Some(el) = doc.elements.get(idx) else {
        return String::new();
    };
    let mut d = el.tag_name.to_ascii_lowercase();
    if let Some(id) = &el.id {
        d.push('#');
        d.push_str(id);
    }
    if let Some(c) = el.attr("class") {
        for class in c.split_whitespace() {
            d.push('.');
            d.push_str(class);
        }
    }
    d
}

/// CDP `Node` JSON. `depth`: 0 = no children, 1 = children without grandchildren, -1 = all.
fn node_json(
    session: &mut Session,
    page: u64,
    doc: &Document,
    node: NodeRef,
    depth: i64,
    parent: Option<u64>,
) -> Value {
    let node_id = session.nodes.id_for(page, node);
    let mut obj = serde_json::Map::new();
    obj.insert("nodeId".into(), json!(node_id));
    obj.insert("backendNodeId".into(), json!(node_id));
    if let Some(p) = parent {
        obj.insert("parentId".into(), json!(p));
    }
    let children: Vec<NodeRef> = match node {
        NodeRef::Document => doc
            .has_doctype
            .then_some(NodeRef::Text(usize::MAX))
            .into_iter()
            .chain(doc.document_element.map(NodeRef::Element))
            .collect(),
        NodeRef::Element(i) => doc.elements.get(i).map_or_else(Vec::new, |e| {
            e.node
                .children
                .iter()
                .map(|c| match c {
                    ChildRef::Element(e) => NodeRef::Element(*e),
                    ChildRef::Text(t) => NodeRef::Text(*t),
                })
                .collect()
        }),
        NodeRef::Text(_) => Vec::new(),
    };
    match node {
        NodeRef::Document => {
            obj.insert("nodeType".into(), json!(9));
            obj.insert("nodeName".into(), json!("#document"));
            obj.insert("localName".into(), json!(""));
            obj.insert("nodeValue".into(), json!(""));
            obj.insert("documentURL".into(), json!(doc.base_uri));
            obj.insert("baseURL".into(), json!(doc.base_uri));
            obj.insert("xmlVersion".into(), json!(""));
            obj.insert("compatibilityMode".into(), json!(if doc.has_doctype { "NoQuirksMode" } else { "QuirksMode" }));
        }
        NodeRef::Element(i) => {
            if let Some(el) = doc.elements.get(i) {
                obj.insert("nodeType".into(), json!(1));
                obj.insert("nodeName".into(), json!(el.tag_name.to_ascii_uppercase()));
                obj.insert("localName".into(), json!(el.tag_name.to_ascii_lowercase()));
                obj.insert("nodeValue".into(), json!(""));
                let mut attrs: Vec<Value> = Vec::new();
                for (k, v) in el.attributes.iter() {
                    attrs.push(json!(k));
                    attrs.push(json!(v));
                }
                if let Some(id) = &el.id {
                    if el.attr("id").is_none() {
                        attrs.push(json!("id"));
                        attrs.push(json!(id));
                    }
                }
                obj.insert("attributes".into(), Value::Array(attrs));
            }
        }
        NodeRef::Text(usize::MAX) => {
            obj.insert("nodeType".into(), json!(10));
            obj.insert("nodeName".into(), json!("html"));
            obj.insert("localName".into(), json!(""));
            obj.insert("nodeValue".into(), json!(""));
            obj.insert("publicId".into(), json!(""));
            obj.insert("systemId".into(), json!(""));
        }
        NodeRef::Text(t) => {
            obj.insert("nodeType".into(), json!(3));
            obj.insert("nodeName".into(), json!("#text"));
            obj.insert("localName".into(), json!(""));
            obj.insert(
                "nodeValue".into(),
                json!(doc
                    .nodes
                    .get(t)
                    .map(|n| n.node_value.clone())
                    .unwrap_or_default()),
            );
        }
    }
    obj.insert("childNodeCount".into(), json!(children.len()));
    if depth != 0 && !children.is_empty() {
        let kids: Vec<Value> = children
            .into_iter()
            .map(|c| node_json(session, page, doc, c, depth - 1, Some(node_id)))
            .collect();
        obj.insert("children".into(), Value::Array(kids));
    }
    Value::Object(obj)
}

pub(super) async fn dom_get_document(session: &mut Session, params: &Value) -> Result<Value, Err> {
    let id = target_id(session)?;
    let doc = clone_document(session, id).await?;
    // `pierce` only matters for shadow roots and iframes, neither of which exist here.
    // -1 asks for the whole subtree
    let depth = match params["depth"].as_i64().unwrap_or(1) {
        d if d < 0 => 100_000,
        d => d,
    };
    let root = node_json(session, id, &doc, NodeRef::Document, depth, None);
    mark_pushed(session, &root);
    Ok(json!({"root": root}))
}

/// Report a page's own edits to a client that mirrors the tree: only for nodes it has been given ids for, and
/// children are sent or merely counted depending on whether the client has them (as Chrome does).
pub(super) async fn emit_dom_events(session: &mut Session, page: u64, events: Vec<crate::cdp::DomEv>) {
    use crate::cdp::DomEv;
    if events.is_empty() || !session.enabled_domains.has(&"DOM".to_string()) {
        return;
    }
    let Ok(doc) = clone_document(session, page).await else { return };
    let node_of = |c: ChildRef| match c {
        ChildRef::Element(i) => NodeRef::Element(i),
        ChildRef::Text(t) => NodeRef::Text(t),
    };
    let mut recount: Vec<u64> = Vec::new();
    for ev in events {
        match ev {
            DomEv::Doc => {
                session.nodes.pushed.clear();
                session.emit_event("DOM.documentUpdated", json!({}));
                return;
            }
            DomEv::Char(t) => {
                if let (Some(id), Some(n)) = (session.nodes.known(page, NodeRef::Text(t)), doc.nodes.get(t)) {
                    session.emit_event("DOM.characterDataModified", json!({"nodeId": id, "characterData": n.node_value}));
                }
            }
            DomEv::Attr(el, name) => {
                let Some(id) = session.nodes.known(page, NodeRef::Element(el)) else { continue };
                let value = doc.elements.get(el).and_then(|e| e.attributes.iter().find(|(k, _)| k.as_ref() as &str == name).map(|(_, v)| v.to_string()));
                match value {
                    Some(v) => session.emit_event("DOM.attributeModified", json!({"nodeId": id, "name": name, "value": v})),
                    None => session.emit_event("DOM.attributeRemoved", json!({"nodeId": id, "name": name})),
                }
            }
            DomEv::Child(parent, added, removed) => {
                let Some(pid) = session.nodes.known(page, NodeRef::Element(parent)) else { continue };
                if !session.nodes.pushed.contains(&pid) {
                    if !recount.contains(&pid) {
                        recount.push(pid);
                    }
                    continue;
                }
                if let Some(c) = added {
                    let kids = doc.elements.get(parent).map(|e| e.node.children.clone()).unwrap_or_default();
                    let at = kids.iter().position(|k| *k == c);
                    let prev = at.and_then(|i| i.checked_sub(1)).and_then(|i| session.nodes.known(page, node_of(kids[i]))).unwrap_or(0);
                    let node = node_json(session, page, &doc, node_of(c), 100_000, Some(pid));
                    mark_pushed(session, &node);
                    session.emit_event("DOM.childNodeInserted", json!({"parentNodeId": pid, "previousNodeId": prev, "node": node}));
                }
                if let Some(c) = removed {
                    if let Some(id) = session.nodes.known(page, node_of(c)) {
                        session.emit_event("DOM.childNodeRemoved", json!({"parentNodeId": pid, "nodeId": id}));
                    }
                }
            }
        }
    }
    for pid in recount {
        if let Some((_, NodeRef::Element(el))) = session.nodes.resolve(pid) {
            let n = doc.elements.get(el).map_or(0, |e| e.node.children.len());
            session.emit_event("DOM.childNodeCountUpdated", json!({"nodeId": pid, "childNodeCount": n}));
        }
    }
}

/// The client was sent these nodes with their children.
fn mark_pushed(session: &mut Session, node: &Value) {
    if let (Some(id), Some(kids)) = (node["nodeId"].as_u64(), node["children"].as_array()) {
        session.nodes.pushed.insert(id);
        for k in kids {
            mark_pushed(session, k);
        }
    }
}

/// A node a query returns is only usable to a client that mirrors the tree (chromedp, DevTools) once the path to it has been
/// announced: Chrome sends `DOM.setChildNodes` for each ancestor whose children the client has not seen, before the answer.
fn push_paths(session: &mut Session, page: u64, doc: &Document, found: &[usize]) {
    if !session.enabled_domains.has(&"DOM".to_string()) {
        return;
    }
    for &i in found {
        let mut chain = Vec::new();
        let mut cur = doc.elements.get(i).and_then(|e| e.node.parent);
        while let Some(p) = cur {
            chain.push(p);
            cur = doc.elements.get(p).and_then(|e| e.node.parent);
        }
        chain.reverse();
        for a in chain {
            let aid = session.nodes.id_for(page, NodeRef::Element(a));
            if session.nodes.pushed.insert(aid) {
                let me = node_json(session, page, doc, NodeRef::Element(a), 1, None);
                let kids = me["children"].clone();
                session.emit_event(
                    "DOM.setChildNodes",
                    json!({"parentId": aid, "nodes": if kids.is_null() { json!([]) } else { kids }}),
                );
            }
        }
    }
}

/// `DOM.requestChildNodes`: announce a node's children with `DOM.setChildNodes`.
pub(super) async fn dom_request_child_nodes(
    session: &mut Session,
    params: &Value,
) -> Result<Value, Err> {
    let (page, node) = node_param(session, params)?;
    let id = target_id(session)?;
    if page != id {
        return Err(no_node());
    }
    let doc = clone_document(session, id).await?;
    let depth = params["depth"].as_i64().unwrap_or(1);
    let parent = session.nodes.id_for(page, node);
    let me = node_json(session, page, &doc, node, depth.max(1), None);
    mark_pushed(session, &me);
    let kids = me["children"].clone();
    session.emit_event(
        "DOM.setChildNodes",
        json!({"parentId": parent, "nodes": if kids.is_null() { json!([]) } else { kids }}),
    );
    Ok(empty())
}

fn selector_scope(session: &Session, params: &Value) -> Result<(u64, Option<usize>), Err> {
    // Chrome requires `nodeId`; a bare selector query is taken to mean the whole document.
    if params.get("nodeId").is_none()
        && params.get("backendNodeId").is_none()
        && params.get("objectId").is_none()
    {
        return Ok((target_id(session)?, None));
    }
    let (page, node) = node_param(session, params)?;
    if Some(page) != target_id(session).ok() {
        return Err(no_node());
    }
    match node {
        NodeRef::Document => Ok((page, None)),
        NodeRef::Element(i) => Ok((page, Some(i))),
        NodeRef::Text(_) => Err(no_node()),
    }
}

async fn run_selector(session: &mut Session, params: &Value) -> Result<(u64, Vec<usize>), Err> {
    let selector = params["selector"]
        .as_str()
        .ok_or((-32602, "missing selector".to_string()))?;
    let (page, scope) = selector_scope(session, params)?;
    let found = {
        let engine = session.engine.lock().await;
        let focused = engine.focused_element(page);
        engine
            .with_document(page, |doc| {
                selector::select_all(selector::Ctx { doc, focused }, scope, selector)
            })
            .ok_or((-32000, "no document".to_string()))?
    };
    let found = found.map_err(|e| (-32000, format!("DOM.querySelector: {}", e.0)))?;
    Ok((page, found))
}

pub(super) async fn dom_query_selector(
    session: &mut Session,
    params: &Value,
) -> Result<Value, Err> {
    let (page, found) = run_selector(session, params).await?;
    if let Some(&first) = found.first() {
        let doc = clone_document(session, page).await?;
        push_paths(session, page, &doc, &[first]);
    }
    // Like Chrome, no match is `nodeId: 0`, not an error.
    let node_id = found
        .first()
        .map_or(0, |&i| session.nodes.id_for(page, NodeRef::Element(i)));
    Ok(json!({ "nodeId": node_id }))
}

pub(super) async fn dom_query_selector_all(
    session: &mut Session,
    params: &Value,
) -> Result<Value, Err> {
    let (page, found) = run_selector(session, params).await?;
    if !found.is_empty() {
        let doc = clone_document(session, page).await?;
        push_paths(session, page, &doc, &found);
    }
    let ids: Vec<u64> = found
        .into_iter()
        .map(|i| session.nodes.id_for(page, NodeRef::Element(i)))
        .collect();
    Ok(json!({ "nodeIds": ids }))
}

pub(super) async fn dom_get_outer_html(
    session: &mut Session,
    params: &Value,
) -> Result<Value, Err> {
    let id = target_id(session)?;
    let doc = clone_document(session, id).await?;
    let html = if params.get("nodeId").is_some()
        || params.get("backendNodeId").is_some()
        || params.get("objectId").is_some()
    {
        match node_param(session, params)?.1 {
            NodeRef::Element(i) => doc.outer_html(i),
            NodeRef::Document => doc.serialize_html(),
            NodeRef::Text(t) => doc
                .nodes
                .get(t)
                .map(|n| n.node_value.clone())
                .unwrap_or_default(),
        }
    } else {
        doc.serialize_html()
    };
    Ok(json!({ "outerHTML": html }))
}

pub(super) async fn dom_describe_node(session: &mut Session, params: &Value) -> Result<Value, Err> {
    let (page, node) = node_param(session, params)?;
    let doc = clone_document(session, page).await?;
    let depth = params["depth"].as_i64().unwrap_or(0);
    Ok(json!({"node": node_json(session, page, &doc, node, depth, None)}))
}

pub(super) async fn dom_resolve_node(session: &mut Session, params: &Value) -> Result<Value, Err> {
    let (page, node) = node_param(session, params)?;
    let doc = clone_document(session, page).await?;
    let id = session.nodes.id_for(page, node);
    let object = match node {
        NodeRef::Element(i) => {
            let tag = doc
                .elements
                .get(i)
                .map(|e| e.tag_name.to_ascii_lowercase())
                .unwrap_or_default();
            json!({
                "type": "object", "subtype": "node", "className": class_name(&tag),
                "description": describe(&doc, i), "objectId": format!("node:{id}")
            })
        }
        NodeRef::Document => json!({
            "type": "object", "subtype": "node", "className": "HTMLDocument",
            "description": "#document", "objectId": format!("node:{id}")
        }),
        NodeRef::Text(_) => json!({
            "type": "object", "subtype": "node", "className": "Text",
            "description": "#text", "objectId": format!("node:{id}")
        }),
    };
    Ok(json!({"object": object}))
}

pub(super) async fn dom_get_attributes(
    session: &mut Session,
    params: &Value,
) -> Result<Value, Err> {
    let (page, idx) = element_param(session, params)?;
    let doc = clone_document(session, page).await?;
    let el = doc.elements.get(idx).ok_or_else(no_node)?;
    let mut attrs: Vec<Value> = Vec::new();
    for (k, v) in el.attributes.iter() {
        attrs.push(json!(k));
        attrs.push(json!(v));
    }
    Ok(json!({"attributes": attrs}))
}

pub(super) async fn dom_focus(session: &mut Session, params: &Value) -> Result<Value, Err> {
    let (page, idx) = element_param(session, params)?;
    let focused = session
        .engine
        .lock()
        .await
        .focus_element(page, idx)
        .map_err(|e| (-32000, e))?;
    flush_page_events(session, page).await;
    if focused {
        Ok(empty())
    } else {
        Err((-32000, "Element is not focusable".to_string()))
    }
}

pub(super) async fn dom_set_file_input_files(
    session: &mut Session,
    params: &Value,
) -> Result<Value, Err> {
    let files: Vec<String> = params["files"]
        .as_array()
        .ok_or((-32602, "missing files".to_string()))?
        .iter()
        .filter_map(|f| f.as_str().map(ToString::to_string))
        .collect();
    let (page, idx) = element_param(session, params)?;
    let doc = clone_document(session, page).await?;
    let el = doc.elements.get(idx).ok_or_else(no_node)?;
    if !is_file_input(el) {
        return Err((
            -32000,
            "Node is not an input element of type file".to_string(),
        ));
    }
    if files.len() > 1 && el.attr("multiple").is_none() {
        return Err((
            -32000,
            "Multiple files are not allowed on this input".to_string(),
        ));
    }
    session.page_state(page).input_files.insert(idx, files);
    {
        let paths = session.page_state(page).input_files.get(&idx).cloned().unwrap_or_default();
        let mut engine = session.engine.lock().await;
        pw::set_input_files_from_paths(&mut engine, page, idx, &paths).map_err(|e| (-32000, e))?;
    }
    flush_page_events(session, page).await;
    Ok(empty())
}

pub(super) async fn dom_get_frame_owner(session: &mut Session, params: &Value) -> Result<Value, Err> {
    let frame = params["frameId"]
        .as_str()
        .ok_or((-32602, "missing frameId".to_string()))?;
    let id = target_id(session)?;
    // an iframe's page: its owner is the iframe element in the parent document
    if let Ok(child) = frame.parse::<u64>() {
        let parent = session.engine.lock().await.frame_parent(child);
        if let Some((p, el)) = parent {
            let node = session.nodes.id_for(p, NodeRef::Element(el));
            return Ok(json!({"backendNodeId": node, "nodeId": node}));
        }
    }
    if frame == id.to_string() {
        // The main frame has no owner element.
        Err((
            -32000,
            "Frame with the given id does not belong to the target.".to_string(),
        ))
    } else {
        Err((-32000, "Frame with the given id was not found.".to_string()))
    }
}

pub(super) async fn dom_get_node_for_location(
    session: &mut Session,
    params: &Value,
) -> Result<Value, Err> {
    let x = params["x"]
        .as_f64()
        .ok_or((-32602, "missing x".to_string()))?;
    let y = params["y"]
        .as_f64()
        .ok_or((-32602, "missing y".to_string()))?;
    let id = target_id(session)?;
    let view = view(session, id).await?;
    let hit = {
        let engine = session.engine.lock().await;
        engine
            .with_document(id, |doc| hit_test(doc, &view, x, y))
            .ok_or((-32000, "no document".to_string()))?
    };
    let idx = hit.ok_or((-32000, "No node found at given location".to_string()))?;
    let node_id = session.nodes.id_for(id, NodeRef::Element(idx));
    Ok(json!({"backendNodeId": node_id, "frameId": id.to_string(), "nodeId": node_id}))
}

fn plain_text_match(doc: &Document, idx: usize, needle: &str) -> bool {
    let Some(el) = doc.elements.get(idx) else {
        return false;
    };
    let n = needle.to_lowercase();
    if el.tag_name.to_lowercase().contains(&n) {
        return true;
    }
    if el
        .attributes
        .iter()
        .any(|(k, v)| k.to_lowercase().contains(&n) || v.to_lowercase().contains(&n))
    {
        return true;
    }
    el.node.children.iter().any(|c| match c {
        ChildRef::Text(t) => doc
            .nodes
            .get(*t)
            .is_some_and(|node| node.node_value.to_lowercase().contains(&n)),
        ChildRef::Element(_) => false,
    })
}

pub(super) async fn dom_perform_search(
    session: &mut Session,
    params: &Value,
) -> Result<Value, Err> {
    let query = params["query"]
        .as_str()
        .ok_or((-32602, "missing query".to_string()))?
        .trim()
        .to_string();
    if query.is_empty() {
        return Err((-32602, "empty query".to_string()));
    }
    if query.starts_with('/') || query.starts_with("xpath") {
        return Err((
            -32000,
            "DOM.performSearch: XPath queries are not supported".to_string(),
        ));
    }
    let id = target_id(session)?;
    let results: Vec<usize> = {
        let engine = session.engine.lock().await;
        let focused = engine.focused_element(id);
        engine
            .with_document(id, |doc| {
                let cx = selector::Ctx { doc, focused };
                let mut hits: Vec<usize> =
                    selector::select_all(cx, None, &query).unwrap_or_default();
                if let Some(root) = doc.document_element {
                    let mut text_hits = Vec::new();
                    if plain_text_match(doc, root, &query) {
                        text_hits.push(root);
                    }
                    doc.walk_children(root, &mut |i, _| {
                        if plain_text_match(doc, i, &query) {
                            text_hits.push(i);
                        }
                    });
                    for h in text_hits {
                        if !hits.contains(&h) {
                            hits.push(h);
                        }
                    }
                }
                hits.sort_unstable();
                hits
            })
            .ok_or((-32000, "no document".to_string()))?
    };
    let search_id = format!("wf-search-{}", session.next_node_id());
    let nodes: Vec<(u64, NodeRef)> = results.iter().map(|&i| (id, NodeRef::Element(i))).collect();
    let count = nodes.len();
    session.searches.insert(search_id.clone(), nodes);
    Ok(json!({"searchId": search_id, "resultCount": count}))
}

pub(super) fn dom_get_search_results(session: &mut Session, params: &Value) -> Result<Value, Err> {
    let sid = params["searchId"]
        .as_str()
        .ok_or((-32602, "missing searchId".to_string()))?;
    let from = params["fromIndex"].as_u64().unwrap_or(0) as usize;
    let to = params["toIndex"].as_u64().unwrap_or(0) as usize;
    let nodes = session
        .searches
        .get(sid)
        .cloned()
        .ok_or((-32000, "No search session with given id found".to_string()))?;
    if from > to || to > nodes.len() {
        return Err((-32000, "Invalid search result range".to_string()));
    }
    let ids: Vec<u64> = nodes[from..to]
        .iter()
        .map(|&(page, node)| session.nodes.id_for(page, node))
        .collect();
    Ok(json!({"nodeIds": ids}))
}

pub(super) fn dom_discard_search_results(
    session: &mut Session,
    params: &Value,
) -> Result<Value, Err> {
    if let Some(sid) = params["searchId"].as_str() {
        session.searches.remove(sid);
    }
    Ok(empty())
}

pub(super) async fn dom_get_flattened_document(
    session: &mut Session,
    _params: &Value,
) -> Result<Value, Err> {
    let id = target_id(session)?;
    let doc = clone_document(session, id).await?;
    let mut out: Vec<Value> = Vec::new();
    let mut stack: Vec<(NodeRef, u64)> = vec![(NodeRef::Document, 0)];
    while let Some((node, parent)) = stack.pop() {
        let mut j = node_json(
            session,
            id,
            &doc,
            node,
            0,
            if parent == 0 { None } else { Some(parent) },
        );
        let me = j["nodeId"].as_u64().unwrap_or(0);
        if let Some(o) = j.as_object_mut() {
            o.remove("children");
        }
        out.push(j);
        let kids: Vec<NodeRef> = match node {
            NodeRef::Document => doc
                .document_element
                .map(NodeRef::Element)
                .into_iter()
                .collect(),
            NodeRef::Element(i) => doc.elements.get(i).map_or_else(Vec::new, |e| {
                e.node
                    .children
                    .iter()
                    .map(|c| match c {
                        ChildRef::Element(e) => NodeRef::Element(*e),
                        ChildRef::Text(t) => NodeRef::Text(*t),
                    })
                    .collect()
            }),
            NodeRef::Text(_) => Vec::new(),
        };
        for k in kids.into_iter().rev() {
            stack.push((k, me));
        }
    }
    Ok(json!({"nodes": out}))
}

pub(super) async fn dom_get_box_model(session: &mut Session, params: &Value) -> Result<Value, Err> {
    let (page, idx) = element_param(session, params)?;
    let v = view(session, page).await?;
    let model = session
        .engine
        .lock()
        .await
        .with_document(page, |doc| box_model(doc, &v, idx))
        .flatten()
        .ok_or((-32000, "Could not compute box model.".to_string()))?;
    Ok(json!({"model": model}))
}

pub(super) async fn dom_get_content_quads(
    session: &mut Session,
    params: &Value,
) -> Result<Value, Err> {
    let (page, idx) = element_param(session, params)?;
    let v = view(session, page).await?;
    let quads = session
        .engine
        .lock()
        .await
        .with_document(page, |doc| {
            if !styled_visible(doc, idx) {
                return None;
            }
            v.rect(idx)
                .map(|r| quad(r.x - v.scroll_x, r.y - v.scroll_y, r.w, r.h))
        })
        .flatten()
        .ok_or((-32000, "Could not compute content quads.".to_string()))?;
    Ok(json!({"quads": [quads]}))
}

pub(super) async fn dom_scroll_into_view_if_needed(
    session: &mut Session,
    params: &Value,
) -> Result<Value, Err> {
    let (page, idx) = element_param(session, params)?;
    let v = view(session, page).await?;
    let rendered = session
        .engine
        .lock()
        .await
        .with_document(page, |doc| is_rendered(doc, &v, idx))
        .unwrap_or(false);
    if !rendered {
        return Err((-32000, "Node does not have a layout object".to_string()));
    }
    let (sx, sy) =
        scroll_target(&v, idx).ok_or((-32000, "Node does not have a layout object".to_string()))?;
    let st = session.page_state(page);
    st.scroll_x = sx;
    st.scroll_y = sy;
    push_env(session, page).await;
    Ok(empty())
}
