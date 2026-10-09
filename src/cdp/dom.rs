use super::*;

// ─────────────────────────────────────────────────────────────────────────────
// §7. DOM DOMAIN
// ─────────────────────────────────────────────────────────────────────────────

pub(super) fn dom_get_document(session: &mut Session) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    let doc = {
        let engine = session
            .engine
            .try_lock()
            .map_err(|_| (-32000, "locked".to_string()))?;
        engine
            .page_document(id)
            .ok_or((-32000, "no document".to_string()))?
            .clone()
    };
    let root_idx = doc.document_element.unwrap_or(0);
    let node_id = session.next_node_id();
    session.node_to_element.put(node_id, root_idx);
    Ok(json!({"root": build_dom_node(&doc, root_idx, Some(node_id), session)}))
}

pub(super) fn dom_query_selector(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let selector = params["selector"]
        .as_str()
        .ok_or((-32602, "missing selector".to_string()))?;
    let id = target_id(session)?;
    let doc = {
        let engine = session
            .engine
            .try_lock()
            .map_err(|_| (-32000, "locked".to_string()))?;
        engine
            .page_document(id)
            .ok_or((-32000, "no document".to_string()))?
            .clone()
    };
    let idx = query_selector_idx(&doc, selector).ok_or((-32000, "not found".to_string()))?;
    let node_id = session.next_node_id();
    session.node_to_element.put(node_id, idx);
    Ok(json!({"nodeId": node_id}))
}

// DOM.querySelectorAll — mirror of `dom_query_selector`. Returns every element that matches
// `#id`, `.class`, or `tag`. Playwright's `locator(...).all()` and `$$eval` flow through
// this. `engine` is not locked for the duration of the lookup, only for the `page_document`
// borrow, so this composes with `Runtime.evaluate` and the dispatch table.
pub(super) fn dom_query_selector_all(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let selector = params["selector"]
        .as_str()
        .ok_or((-32602, "missing selector".to_string()))?;
    let id = target_id(session)?;
    let doc = {
        let engine = session
            .engine
            .try_lock()
            .map_err(|_| (-32000, "locked".to_string()))?;
        engine
            .page_document(id)
            .ok_or((-32000, "no document".to_string()))?
            .clone()
    };
    let mut matches = Vec::new();
    if let Some(id_val) = selector.strip_prefix('#') {
        if let Some(idx) = doc.get_element_by_id(id_val) {
            matches.push(idx);
        }
    } else if let Some(class) = selector.strip_prefix('.') {
        if let Some(root) = doc.document_element {
            doc.walk_children(root, &mut |idx, el| {
                if el.has_class(class) {
                    matches.push(idx);
                }
            });
        }
    } else if is_supported_bare_tag_selector(selector) {
        matches.extend(doc.get_elements_by_tag_name(selector));
    } else {
        // Anything that isn't `#id`, `.class`, or a bare HTML tag name (e.g.
        // `a[href]`, `div > p`, `*:not(.x)`, `header, footer`, `input#x`) is a CSS
        // selector webfold does not implement. Returning an empty `nodeIds` array
        // would be indistinguishable from "no matches" — a real test reading
        // `locator('a[href]').count()` would get 0 and silently miss every link. The
        // CDP error surfaces the gap on the first call instead.
        return Err((
            -32000,
            format!(
                "unsupported selector: {selector:?} - DOM.querySelectorAll only \
                 evaluates `#id`, `.class`, and bare HTML tag names; the full CSS \
                 engine is not implemented"
            ),
        ));
    }
    let mut node_ids = Vec::with_capacity(matches.len());
    for idx in matches {
        let node_id = session.next_node_id();
        session.node_to_element.put(node_id, idx);
        node_ids.push(node_id as i64);
    }
    Ok(json!({ "nodeIds": node_ids }))
}

pub(super) fn dom_get_outer_html(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let _node_id = params["nodeId"].as_i64().unwrap_or(0);
    let id = target_id(session)?;
    let doc = {
        let engine = session
            .engine
            .try_lock()
            .map_err(|_| (-32000, "locked".to_string()))?;
        engine
            .page_document(id)
            .ok_or((-32000, "no document".to_string()))?
            .clone()
    };
    let idx = doc.document_element.unwrap_or(0);
    Ok(json!({"outerHTML": doc.inner_html(idx)}))
}
pub(super) fn query_selector_idx(doc: &crate::dom::Document, selector: &str) -> Option<usize> {
    if let Some(id) = selector.strip_prefix('#') {
        return doc.get_element_by_id(id);
    }
    if let Some(class) = selector.strip_prefix('.') {
        let root = doc.document_element?;
        let mut found = None;
        doc.walk_children(root, &mut |idx, el| {
            if found.is_none() && el.has_class(class) {
                found = Some(idx);
            }
        });
        return found;
    }
    if !is_supported_bare_tag_selector(selector) {
        return None;
    }
    doc.get_elements_by_tag_name(selector).first().copied()
}

/// True iff `selector` is a bare HTML tag name (e.g. `p`, `a`, `h1`, `custom-element`).
/// CSS selectors with combinators (`>`, `+`, `~`, `,`, ` `), attribute brackets
/// (`[attr]`, `[attr=val]`), pseudo-classes (`:hover`, `::before`), the universal
/// selector (`*`), or any non-tag-name character are rejected. The bare-tag branch in
/// `dom_query_selector` / `dom_query_selector_all` would otherwise forward them to
/// `Document::get_elements_by_tag_name` which only matches by literal tag name and so
/// returns an empty list — silently indistinguishable from "no matches".
pub(super) fn is_supported_bare_tag_selector(selector: &str) -> bool {
    if selector.is_empty() {
        return false;
    }
    selector
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-')
}

pub(super) fn build_dom_node(
    doc: &crate::dom::Document,
    idx: usize,
    node_id: Option<u64>,
    session: &mut Session,
) -> Value {
    let Some(el) = doc.elements.get(idx) else {
        return json!({
            "nodeId": node_id.unwrap_or(0), "nodeType": 1,
            "nodeName": "HTML", "localName": "html", "childNodeCount": 0
        });
    };
    let mut children = Vec::new();
    for &child_ref in &el.node.children {
        match child_ref {
            crate::dom::ChildRef::Text(text_idx) => {
                if let Some(node) = doc.nodes.get(text_idx) {
                    children.push(json!({
                        "nodeType": 3, "nodeName": "#text", "nodeValue": node.node_value
                    }));
                }
            }
            crate::dom::ChildRef::Element(child_idx) => {
                let nid = session.next_node_id();
                session.node_to_element.put(nid, child_idx);
                children.push(build_dom_node(doc, child_idx, Some(nid), session));
            }
        }
    }
    let attrs: Vec<Value> = el
        .attributes
        .iter()
        .flat_map(|(k, v)| [json!(k), json!(v)])
        .collect();
    json!({
        "nodeId": node_id.unwrap_or(0), "nodeType": 1,
        "nodeName": el.tag_name.to_uppercase(), "localName": el.tag_name,
        "childNodeCount": children.len(), "children": children, "attributes": attrs
    })
}
