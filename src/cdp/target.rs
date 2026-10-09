use super::*;

// ─────────────────────────────────────────────────────────────────────────────
// §4. TARGET DOMAIN
// ─────────────────────────────────────────────────────────────────────────────

pub(super) async fn target_create(
    session: &mut Session,
    params: Value,
) -> Result<Value, (i64, String)> {
    let url = params["url"].as_str().unwrap_or("about:blank");
    let _permit = if !url.is_empty() && url != "about:blank" {
        Some(session.acquire_navigation().await?)
    } else {
        None
    };
    let mut engine = session.engine.lock().await;
    let id = engine.new_page(url);
    let target_id = id.to_string();
    if !url.is_empty() && url != "about:blank" {
        let _ = engine.goto_async(id, url).await;
    }
    drop(engine);
    session.target_id = Some(target_id.clone());
    session.emit_event(
        "Target.targetCreated",
        json!({
            "targetInfo": {
                "targetId": target_id,
                "type": "page",
                "title": "",
                "url": url,
                "attached": true,
                "browserContextId": "default"
            }
        }),
    );
    if session.auto_attach {
        emit_attached(session, &target_id);
    }
    Ok(json!({ "targetId": target_id }))
}

pub(super) async fn target_close(
    session: &mut Session,
    params: Value,
) -> Result<Value, (i64, String)> {
    let tid = params["targetId"]
        .as_str()
        .or_else(|| session.target_id.as_deref())
        .ok_or((-32000, "no target".to_string()))?
        .to_string();
    let id = tid
        .parse::<u64>()
        .map_err(|_| (-32000, "bad targetId".to_string()))?;
    // The page's execution contexts die with it.
    let contexts = session
        .pages
        .remove(&id)
        .map(|st| st.contexts)
        .unwrap_or_default();
    for (ctx_id, unique) in contexts {
        session.emit_event_for(
            Some(&tid),
            "Runtime.executionContextDestroyed",
            json!({"executionContextId": ctx_id, "executionContextUniqueId": unique}),
        );
    }
    session.engine.lock().await.close_page(id);
    if session.target_id.as_deref() == Some(&tid) {
        session.target_id = None;
    }
    session.attached.remove(&tid);
    session.emit_event("Target.targetDestroyed", json!({"targetId": tid}));
    Ok(json!({ "success": true }))
}

pub(super) fn target_attach(session: &mut Session, params: &Value) -> Result<Value, (i64, String)> {
    let target_id = params["targetId"]
        .as_str()
        .ok_or((-32602, "missing targetId".to_string()))?;
    session.target_id = Some(target_id.to_string());
    Ok(json!({ "sessionId": target_id.to_string() }))
}
