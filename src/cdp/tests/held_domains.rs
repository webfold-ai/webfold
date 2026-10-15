//! The held CDP methods, driven through the production path: `dispatch` for the commands and the
//! protocol emitters (`emit_load_events`, `finish_download`, `audit_document`) for the events the
//! page produces. Each test checks an observable effect the Chrome DevTools Protocol defines.

use super::*;
use crate::cdp::lifecycle::{emit_load_events, LoadKind};
use crate::engine::{Engine, PendingDownload};

fn page_session() -> (Session, mpsc::UnboundedReceiver<Value>, u64) {
    let (tx, rx) = mpsc::unbounded_channel();
    let mut eng = Engine::new();
    let id = eng.new_page("about:blank");
    let mut session = Session::new(Arc::new(Mutex::new(eng)), tx);
    session.target_id = Some(id.to_string());
    (session, rx, id)
}

/// The methods of every event sent so far, in order.
fn drain(rx: &mut mpsc::UnboundedReceiver<Value>) -> Vec<Value> {
    let mut out = Vec::new();
    while let Ok(v) = rx.try_recv() {
        out.push(v);
    }
    out
}

fn methods(events: &[Value]) -> Vec<&str> {
    events.iter().filter_map(|e| e["method"].as_str()).collect()
}

fn lifecycle_names(events: &[Value]) -> Vec<String> {
    events
        .iter()
        .filter(|e| e["method"] == "Page.lifecycleEvent")
        .filter_map(|e| e["params"]["name"].as_str().map(str::to_string))
        .collect()
}

#[tokio::test]
async fn page_events_need_page_enable_and_lifecycle_needs_its_own_switch() {
    let (mut s, mut rx, id) = page_session();
    s.page_state(id).loader_id = "L1".to_string();

    emit_load_events(&mut s, id, "https://a.test/", "L1", LoadKind::NewDocument);
    let silent = drain(&mut rx);
    assert!(
        !methods(&silent)
            .iter()
            .any(|m| m.starts_with("Page.") || m.starts_with("Runtime.")),
        "no Page or Runtime event before Page.enable / Runtime.enable: {:?}",
        methods(&silent)
    );

    dispatch(&mut s, "Page.enable", json!({})).await.unwrap();
    emit_load_events(&mut s, id, "https://a.test/", "L1", LoadKind::NewDocument);
    let enabled = drain(&mut rx);
    let m = methods(&enabled);
    for want in [
        "Page.frameNavigated",
        "Page.domContentEventFired",
        "Page.loadEventFired",
        "Page.frameStoppedLoading",
    ] {
        assert!(m.contains(&want), "{want} missing after Page.enable: {m:?}");
    }
    assert!(
        lifecycle_names(&enabled).is_empty(),
        "lifecycle needs its own switch"
    );

    dispatch(
        &mut s,
        "Page.setLifecycleEventsEnabled",
        json!({ "enabled": true }),
    )
    .await
    .unwrap();
    let replay = drain(&mut rx);
    assert_eq!(
        lifecycle_names(&replay),
        [
            "commit",
            "DOMContentLoaded",
            "load",
            "networkAlmostIdle",
            "networkIdle"
        ],
        "enabling replays the current document's events in Chrome's order, without init"
    );

    emit_load_events(&mut s, id, "https://a.test/", "L1", LoadKind::NewDocument);
    let live = drain(&mut rx);
    assert_eq!(
        lifecycle_names(&live),
        [
            "commit",
            "DOMContentLoaded",
            "load",
            "networkAlmostIdle",
            "networkIdle"
        ],
    );
}

#[tokio::test]
async fn runtime_events_need_runtime_enable() {
    let (mut s, mut rx, id) = page_session();
    s.page_state(id).loader_id = "L1".to_string();
    emit_load_events(&mut s, id, "https://a.test/", "L1", LoadKind::NewDocument);
    let before = drain(&mut rx);
    assert!(!methods(&before).contains(&"Runtime.executionContextsCleared"));
    assert!(!methods(&before).contains(&"Runtime.executionContextCreated"));

    dispatch(&mut s, "Runtime.enable", json!({})).await.unwrap();
    drain(&mut rx);
    emit_load_events(&mut s, id, "https://a.test/", "L1", LoadKind::NewDocument);
    let after = drain(&mut rx);
    assert!(methods(&after).contains(&"Runtime.executionContextsCleared"));
    assert!(methods(&after).contains(&"Runtime.executionContextCreated"));
}

#[tokio::test]
async fn enables_are_per_page_not_per_connection() {
    let (mut s, _rx, first) = page_session();
    let second = s.engine.lock().await.new_page("about:blank");
    dispatch(&mut s, "Page.enable", json!({})).await.unwrap();
    assert!(s.page_state(first).page_enabled);
    assert!(
        !s.page_state(second).page_enabled,
        "another page's enable does not apply here"
    );
}

#[tokio::test]
async fn log_streams_engine_entries_and_replays_once_per_enabled_period() {
    let (mut s, mut rx, id) = page_session();
    domains::log_entry(
        &mut s,
        id,
        2,
        "error",
        "Failed to load resource",
        "https://x.test/",
    );
    assert!(drain(&mut rx).is_empty(), "a disabled Log sends nothing");

    dispatch(&mut s, "Log.enable", json!({})).await.unwrap();
    let replayed = drain(&mut rx);
    assert_eq!(
        methods(&replayed),
        ["Log.entryAdded"],
        "the stored entry is replayed on enable"
    );
    assert_eq!(replayed[0]["params"]["entry"]["source"], "network");

    dispatch(&mut s, "Log.enable", json!({})).await.unwrap();
    assert!(
        drain(&mut rx).is_empty(),
        "enabling an enabled Log does not replay again"
    );

    domains::log_entry(&mut s, id, 2, "error", "again", "https://x.test/");
    assert_eq!(methods(&drain(&mut rx)), ["Log.entryAdded"]);

    // Console API calls (source 13) and uncaught exceptions (14) are Runtime events, not Log.
    domains::log_entry(&mut s, id, 13, "log", "hi", "");
    domains::log_entry(&mut s, id, 14, "error", "boom", "");
    assert!(drain(&mut rx).is_empty());
    assert_eq!(s.page_state(id).log.buffer.len(), 2);
}

#[tokio::test]
async fn performance_counts_only_while_enabled() {
    let (mut s, mut rx, id) = page_session();
    s.page_state(id).loader_id = "L1".to_string();
    let empty = dispatch(&mut s, "Performance.getMetrics", json!({}))
        .await
        .unwrap();
    assert_eq!(empty["metrics"], json!([]), "no metrics while disabled");

    emit_load_events(&mut s, id, "https://a.test/", "L1", LoadKind::NewDocument);
    assert_eq!(
        s.page_state(id).perf.documents,
        0,
        "a disabled counter does not move"
    );
    drain(&mut rx);

    dispatch(&mut s, "Performance.enable", json!({}))
        .await
        .unwrap();
    emit_load_events(&mut s, id, "https://a.test/", "L1", LoadKind::NewDocument);
    let got = dispatch(&mut s, "Performance.getMetrics", json!({}))
        .await
        .unwrap();
    let metrics = got["metrics"].as_array().expect("metrics list");
    assert_eq!(metrics.len(), 13);
    let docs = metrics.iter().find(|m| m["name"] == "Documents").unwrap();
    assert_eq!(docs["value"], 1.0);
    let ts = metrics.iter().find(|m| m["name"] == "Timestamp").unwrap();
    assert!(ts["value"].as_f64().unwrap() > 0.0);
}

#[tokio::test]
async fn download_behavior_refusals_follow_the_kernel_order() {
    let (mut s, _rx, _id) = page_session();
    let err = |r: Result<Value, (i64, String)>| r.unwrap_err();
    let e = err(dispatch(
        &mut s,
        "Browser.setDownloadBehavior",
        json!({"behavior": "allow"}),
    )
    .await);
    assert_eq!(e.0, -32602);
    let e = err(dispatch(
        &mut s,
        "Browser.setDownloadBehavior",
        json!({"behavior": "bogus"}),
    )
    .await);
    assert_eq!(e.0, -32602);
    let e = err(dispatch(
        &mut s,
        "Browser.setDownloadBehavior",
        json!({"behavior": "allow", "downloadPath": "/tmp/x", "browserContextId": "nope"}),
    )
    .await);
    assert_eq!(e.0, -32602);
    assert!(e.1.contains("browserContextId"));
    dispatch(
        &mut s,
        "Browser.setDownloadBehavior",
        json!({"behavior": "deny"}),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn allowed_download_is_written_and_commits_no_document() {
    let (mut s, mut rx, id) = page_session();
    let dir = std::env::temp_dir().join(format!("webfold-held-dl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dispatch(
        &mut s,
        "Browser.setDownloadBehavior",
        json!({"behavior": "allow", "downloadPath": dir.display().to_string()}),
    )
    .await
    .unwrap();
    dispatch(&mut s, "Page.enable", json!({})).await.unwrap();
    drain(&mut rx);

    let download = PendingDownload {
        url: "https://a.test/files/report.pdf".to_string(),
        suggested_name: "re/port.pdf".to_string(),
        body: b"%PDF-held".to_vec(),
    };
    let reply = domains::finish_download(&mut s, id, "1", "L1", download)
        .await
        .unwrap();
    assert_eq!(reply["errorText"], "net::ERR_ABORTED");
    let written = dir.join("re_port.pdf");
    assert_eq!(std::fs::read(&written).unwrap(), b"%PDF-held");

    let events = drain(&mut rx);
    let m = methods(&events);
    assert!(m.contains(&"Browser.downloadWillBegin"));
    assert!(m.contains(&"Page.frameStoppedLoading"));
    assert!(
        !m.contains(&"Page.frameNavigated"),
        "a download commits no document"
    );
    let progress = events
        .iter()
        .find(|e| e["method"] == "Browser.downloadProgress")
        .expect("progress event");
    assert_eq!(progress["params"]["state"], "completed");
    assert_eq!(progress["params"]["receivedBytes"], 9);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn focus_emulation_gives_document_focus_and_one_front_page() {
    let (mut s, _rx, first) = page_session();
    dispatch(
        &mut s,
        "Emulation.setFocusEmulationEnabled",
        json!({"enabled": true}),
    )
    .await
    .unwrap();
    assert!(
        s.engine.lock().await.page_has_focus(first),
        "focus emulation focuses the page"
    );
    dispatch(
        &mut s,
        "Emulation.setFocusEmulationEnabled",
        json!({"enabled": false}),
    )
    .await
    .unwrap();
    assert!(!s.engine.lock().await.page_has_focus(first));

    // Two targets: the one created last is the front page, the other is in the background.
    let a = dispatch(&mut s, "Target.createTarget", json!({"url": ""}))
        .await
        .unwrap();
    let b = dispatch(&mut s, "Target.createTarget", json!({"url": ""}))
        .await
        .unwrap();
    let a_id: u64 = a["targetId"].as_str().unwrap().parse().unwrap();
    let b_id: u64 = b["targetId"].as_str().unwrap().parse().unwrap();
    let engine = s.engine.lock().await;
    assert!(engine.page_has_focus(b_id));
    assert!(
        !engine.page_has_focus(a_id),
        "a background page does not have focus"
    );
}

#[tokio::test]
async fn run_if_waiting_for_debugger_releases_a_held_target_once() {
    let (mut s, mut rx, _id) = page_session();
    dispatch(
        &mut s,
        "Target.setAutoAttach",
        json!({"autoAttach": true, "waitForDebuggerOnStart": true}),
    )
    .await
    .unwrap();
    let created = dispatch(&mut s, "Target.createTarget", json!({"url": "about:blank"}))
        .await
        .unwrap();
    let new_id: u64 = created["targetId"].as_str().unwrap().parse().unwrap();
    let events = drain(&mut rx);
    let attached = events
        .iter()
        .find(|e| {
            e["method"] == "Target.attachedToTarget"
                && e["params"]["targetInfo"]["targetId"] == new_id.to_string()
        })
        .expect("the held target is announced");
    assert_eq!(attached["params"]["waitingForDebugger"], true);
    assert!(
        s.page_state(new_id).held_start.is_some(),
        "its start is held"
    );

    s.target_id = Some(new_id.to_string());
    dispatch(&mut s, "Runtime.runIfWaitingForDebugger", json!({}))
        .await
        .unwrap();
    assert!(s.page_state(new_id).held_start.is_none(), "released");
    dispatch(&mut s, "Runtime.runIfWaitingForDebugger", json!({}))
        .await
        .unwrap();
}

#[tokio::test]
async fn mixed_content_is_audited_for_an_https_document() {
    let (mut s, mut rx, id) = page_session();
    s.engine
        .lock()
        .await
        .set_page_html(
            id,
            "<img src=\"http://img.test/a.png\"><link rel=\"stylesheet\" href=\"http://css.test/a.css\">",
            "https://a.test/",
        )
        .unwrap();
    dispatch(&mut s, "Audits.enable", json!({})).await.unwrap();
    drain(&mut rx);
    domains::audit_document(&mut s, id, "https://a.test/").await;
    let issues: Vec<Value> = drain(&mut rx)
        .into_iter()
        .filter(|e| e["method"] == "Audits.issueAdded")
        .collect();
    assert_eq!(
        issues.len(),
        2,
        "one issue per insecure subresource: {issues:?}"
    );
    let statuses: Vec<&str> = issues
        .iter()
        .filter_map(|e| {
            e["params"]["issue"]["details"]["mixedContentIssueDetails"]["resolutionStatus"].as_str()
        })
        .collect();
    assert!(
        statuses.contains(&"MixedContentAutomaticallyUpgraded"),
        "{statuses:?}"
    );
    assert!(statuses.contains(&"MixedContentBlocked"), "{statuses:?}");
}

#[tokio::test]
async fn audits_and_performance_refusals_are_gone() {
    let (mut s, _rx, _id) = page_session();
    dispatch(&mut s, "Performance.enable", json!({}))
        .await
        .unwrap();
    dispatch(&mut s, "Audits.enable", json!({})).await.unwrap();
    dispatch(&mut s, "Performance.disable", json!({}))
        .await
        .unwrap();
    dispatch(&mut s, "Audits.disable", json!({})).await.unwrap();
}

#[tokio::test]
async fn set_cookie_applies_the_cookie_rules() {
    let (mut s, _rx, _id) = page_session();
    // SameSite=None without Secure is excluded (RFC 6265bis 5.7).
    let r = dispatch(
        &mut s,
        "Network.setCookie",
        json!({"name": "a", "value": "1", "url": "https://x.test/", "sameSite": "None", "secure": false}),
    )
    .await
    .unwrap();
    assert_eq!(r["success"], false);
    // A Secure cookie from an insecure origin is excluded.
    let r = dispatch(
        &mut s,
        "Network.setCookie",
        json!({"name": "b", "value": "2", "url": "http://x.test/", "secure": true}),
    )
    .await
    .unwrap();
    assert_eq!(r["success"], false);
    // The same cookie set from a secure origin is stored.
    let r = dispatch(
        &mut s,
        "Network.setCookie",
        json!({"name": "b", "value": "2", "url": "https://x.test/", "secure": true}),
    )
    .await
    .unwrap();
    assert_eq!(r["success"], true);
}
