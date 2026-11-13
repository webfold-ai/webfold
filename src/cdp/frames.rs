//! Child frames on the wire: the frame tree, the `Page.frame*` events for `<iframe>` documents, and routing a command
//! that names a frame's execution context or object to the frame's page.

use super::*;

/// The `Frame` object of page `id` (a top-level page or an iframe's page).
pub(super) async fn frame_json(session: &mut Session, id: u64) -> Value {
    let loader = session.loader_id(id);
    let (url, parent, name) = {
        let engine = session.engine.lock().await;
        let url = engine.page_url(id).unwrap_or("").to_string();
        let parent = engine.frame_parent(id);
        let name = parent.and_then(|(p, el)| {
            engine
                .with_document(p, |d| {
                    d.elements.get(el).and_then(|e| {
                        e.attr("name")
                            .or_else(|| e.attr("id"))
                            .map(ToString::to_string)
                    })
                })
                .flatten()
        });
        (url, parent, name)
    };
    let mut f = json!({
        "id": id.to_string(),
        "loaderId": loader,
        "url": url,
        "domainAndRegistry": "",
        "securityOrigin": origin_for_url(&url),
        "mimeType": "text/html",
        "secureContextType": "InsecureScheme",
        "crossOriginIsolatedContextType": "NotIsolated",
        "gatedAPIFeatures": []
    });
    if let Some((p, _)) = parent {
        f["parentId"] = json!(p.to_string());
    }
    if let Some(n) = name {
        f["name"] = json!(n);
    }
    f
}

/// The frame tree below page `id`, children in the order the frames were created.
pub(super) fn frame_tree<'a>(
    session: &'a mut Session,
    id: u64,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send + 'a>> {
    Box::pin(async move {
        let frame = frame_json(session, id).await;
        let kids: Vec<u64> = {
            let mut engine = session.engine.lock().await;
            engine.sync_frames(id);
            engine
                .frame_children(id)
                .into_iter()
                .map(|(_, c)| c)
                .collect()
        };
        let mut children = Vec::new();
        for c in kids {
            children.push(frame_tree(session, c).await);
        }
        let mut t = json!({"frame": frame});
        if !children.is_empty() {
            t["childFrames"] = Value::Array(children);
        }
        t
    })
}

/// Run `f` with the events it emits addressed to `page`'s session.
pub(super) fn with_target<T>(
    session: &mut Session,
    page: u64,
    f: impl FnOnce(&mut Session) -> T,
) -> T {
    let saved = session.target_id.replace(page.to_string());
    let out = f(session);
    session.target_id = saved;
    out
}

/// A frame's document is loaded: the client of the top-level page learns of the frame, its navigation and contexts.
pub(super) async fn announce_frame(session: &mut Session, child: u64) {
    let root = session.engine.lock().await.frame_root(child);
    if root == child {
        return;
    }
    let parent = session
        .engine
        .lock()
        .await
        .frame_parent(child)
        .map(|(p, _)| p)
        .unwrap_or(root);
    session
        .frame_roots
        .insert(child.to_string(), root.to_string());
    let frame = frame_json(session, child).await;
    let url = frame["url"].as_str().unwrap_or("").to_string();
    let loader = frame["loaderId"].as_str().unwrap_or("").to_string();
    let frame_id = child.to_string();
    let attached = session.page_state(child).frame_attached;
    with_target(session, root, |s| {
        if !attached {
            s.emit_event(
                "Page.frameAttached",
                json!({"frameId": frame_id, "parentFrameId": parent.to_string(), "stack": {"callFrames": []}}),
            );
            s.emit_event("Page.frameStartedLoading", json!({"frameId": frame_id}));
        }
        s.emit_event("Page.frameNavigated", json!({"frame": frame}));
    });
    session.page_state(child).frame_attached = true;
    // the frame's own contexts (default and the client's isolated worlds), announced on the top-level page's session
    let saved = session.target_id.replace(root.to_string());
    let origin = origin_for_url(&url);
    session.page_state(child).contexts.clear();
    let ctx_id = session.next_node_id();
    session.page_state(child).contexts.push((
        ctx_id,
        format!("wf-ctx-{frame_id}-{ctx_id}"),
        String::new(),
    ));
    session.page_state(child).main_context = Some(ctx_id);
    dispatch::emit_execution_context(session, &frame_id, ctx_id, &origin);
    for world in session.isolated_worlds.clone() {
        let wctx = session.next_node_id();
        session.page_state(child).contexts.push((
            wctx,
            format!("wf-ctx-{frame_id}-{wctx}"),
            world.clone(),
        ));
        page::emit_isolated_context(session, &frame_id, &world, wctx);
    }
    session.target_id = saved;
    with_target(session, root, |s| {
        for (code, name) in [
            (held::nav::COMMIT, "init"),
            (held::nav::DOM_CONTENT_EVENT_FIRED, "DOMContentLoaded"),
            (held::nav::LOAD_EVENT_FIRED, "load"),
        ] {
            let _ = code;
            s.emit_event(
                "Page.lifecycleEvent",
                json!({"frameId": frame_id, "loaderId": loader, "name": name, "timestamp": monotonic_seconds()}),
            );
        }
        s.emit_event("Page.frameStoppedLoading", json!({"frameId": frame_id}));
    });
}

/// An iframe left the document.
pub(super) fn announce_detached(session: &mut Session, child: u64) {
    let root = session.frame_roots.remove(&child.to_string());
    let frame_id = child.to_string();
    if let Some(root) = root {
        session.emit_event_for(
            Some(&root),
            "Page.frameDetached",
            json!({"frameId": frame_id, "reason": "remove"}),
        );
    }
    session.pages.remove(&child);
}

/// The page whose world a command addresses when it names an execution context or a held object of a frame.
pub(super) async fn page_for_params(session: &mut Session, params: &Value) -> Option<u64> {
    let current = session.target_id.as_deref()?.parse::<u64>().ok()?;
    if let Some(ctx) = params["executionContextId"]
        .as_u64()
        .or_else(|| params["contextId"].as_u64())
    {
        let subtree = session.engine.lock().await.frame_subtree(current);
        for p in subtree {
            if session
                .page_state(p)
                .contexts
                .iter()
                .any(|(id, _, _)| *id == ctx)
            {
                return Some(p);
            }
        }
        return None;
    }
    let object = params["objectId"].as_str()?;
    let owner = if let Some((_, page)) = object.split_once('@') {
        page.parse().ok()?
    } else if let Some(rest) = object.strip_prefix("wf-obj:") {
        rest.split(':').next()?.parse().ok()?
    } else {
        let n = object.strip_prefix("node:")?.parse::<u64>().ok()?;
        session.nodes.resolve(n).map(|(owner, _)| owner)?
    };
    // Only a frame of this target's own tree is addressable. A held object of another top-level
    // page is not in this session's world (Chrome: "Could not find object with given id"); the
    // call stays here, where resolving the id fails with that page's own error.
    let subtree = session.engine.lock().await.frame_subtree(current);
    subtree.contains(&owner).then_some(owner)
}
