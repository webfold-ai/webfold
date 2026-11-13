//! The held CDP methods, driven through the production path: `dispatch` for the commands and the
//! protocol emitters (`emit_load_events`, `finish_download`, `audit_document`) for the events the
//! page produces. Each test checks an observable effect the Chrome DevTools Protocol defines.

use super::*;
use crate::cdp::lifecycle::{emit_load_events, LoadKind};
use crate::engine::{Engine, PendingDownload};

fn page_session() -> (Session, mpsc::UnboundedReceiver<Value>, u64) {
    let (tx, rx) = mpsc::unbounded_channel();
    let mut eng = Engine::new();
    // As the engine a CDP server owns (`serve_listener`).
    eng.set_capture_downloads(true);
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

    domains::perf_bump(&mut s, id, |p| &mut p.layout_count, 1);
    assert_eq!(
        s.page_state(id).perf.layout_count,
        0,
        "a disabled counter does not move"
    );
    emit_load_events(&mut s, id, "https://a.test/", "L1", LoadKind::NewDocument);
    drain(&mut rx);

    dispatch(&mut s, "Performance.enable", json!({}))
        .await
        .unwrap();
    domains::perf_bump(&mut s, id, |p| &mut p.layout_count, 1);
    assert_eq!(
        s.page_state(id).perf.layout_count,
        1,
        "an enabled counter moves"
    );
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
async fn performance_documents_is_the_live_count_not_a_navigation_tally() {
    let (mut s, mut rx, id) = page_session();
    s.page_state(id).loader_id = "L1".to_string();
    dispatch(&mut s, "Performance.enable", json!({}))
        .await
        .unwrap();
    // Enabled after the about:blank document already exists (Puppeteer's newPage order).
    let fresh = dispatch(&mut s, "Performance.getMetrics", json!({}))
        .await
        .unwrap();
    assert_metric_order(&fresh, "fresh about:blank");
    assert_eq!(metric(&fresh, "Documents"), 1.0);
    assert_eq!(metric(&fresh, "Frames"), 1.0);
    drain(&mut rx);

    for _ in 0..10 {
        emit_load_events(&mut s, id, "https://a.test/", "L1", LoadKind::NewDocument);
    }
    let after = dispatch(&mut s, "Performance.getMetrics", json!({}))
        .await
        .unwrap();
    assert_metric_order(&after, "after ten navigations");
    assert_eq!(
        metric(&after, "Documents"),
        1.0,
        "ten navigations, one live document"
    );
    assert_eq!(metric(&after, "Frames"), 1.0);
}

/// `1 <= Frames <= Documents <= Nodes` and `JSHeapUsedSize <= JSHeapTotalSize`, the invariants
/// `MoliSpec.HeldCdp.consistent` states for any target with a loaded document.
fn assert_metric_order(got: &Value, when: &str) {
    let frames = metric(got, "Frames");
    let documents = metric(got, "Documents");
    let nodes = metric(got, "Nodes");
    assert!(1.0 <= frames, "{when}: Frames {frames} >= 1");
    assert!(
        frames <= documents,
        "{when}: Frames {frames} <= Documents {documents}"
    );
    assert!(
        documents <= nodes,
        "{when}: Documents {documents} <= Nodes {nodes}"
    );
    assert!(
        metric(got, "JSHeapUsedSize") <= metric(got, "JSHeapTotalSize"),
        "{when}: heap used <= total"
    );
}

fn metric(got: &Value, name: &str) -> f64 {
    got["metrics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == name)
        .unwrap_or_else(|| panic!("{name} missing"))["value"]
        .as_f64()
        .unwrap()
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

/// The bytes a binary download must arrive with: every byte value, twice.
fn all_bytes() -> Vec<u8> {
    (0..=255u8).chain(0..=255u8).collect()
}

/// A one-shot HTTP/1.1 server on 127.0.0.1: a request for `path` gets the route's status,
/// headers and body; any other path gets a 404. Returns the base URL.
async fn http_fixture(
    routes: Vec<(
        &'static str,
        u16,
        Vec<(&'static str, &'static str)>,
        Vec<u8>,
    )>,
) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("addr"));
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let routes = routes.clone();
            tokio::spawn(async move {
                let mut req = Vec::new();
                let mut buf = [0u8; 1024];
                while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => req.extend_from_slice(&buf[..n]),
                    }
                }
                let line = String::from_utf8_lossy(&req);
                let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (status, headers, body) = match routes.iter().find(|r| r.0 == path) {
                    Some((_, status, headers, body)) => (*status, headers.clone(), body.clone()),
                    None => (404, Vec::new(), b"not found".to_vec()),
                };
                let mut head = format!("HTTP/1.1 {status} X\r\n");
                for (k, v) in headers {
                    head.push_str(&format!("{k}: {v}\r\n"));
                }
                head.push_str(&format!(
                    "Content-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                ));
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&body).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    base
}

#[tokio::test]
async fn allowed_download_is_written_and_commits_no_document() {
    let (mut s, mut rx, id) = page_session();
    let dir = std::env::temp_dir().join(format!("webfold-held-dl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dispatch(
        &mut s,
        "Browser.setDownloadBehavior",
        json!({"behavior": "allow", "downloadPath": dir.display().to_string(), "eventsEnabled": true}),
    )
    .await
    .unwrap();
    dispatch(&mut s, "Page.enable", json!({})).await.unwrap();
    drain(&mut rx);

    let download = PendingDownload {
        url: "https://a.test/files/report.pdf".to_string(),
        suggested_name: "re/port.pdf".to_string(),
        status: 200,
        headers: Vec::new(),
        body: b"%PDF-held".to_vec(),
        expected_bytes: None,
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
    let states: Vec<&str> = events
        .iter()
        .filter(|e| e["method"] == "Browser.downloadProgress")
        .filter_map(|e| e["params"]["state"].as_str())
        .collect();
    assert_eq!(
        states,
        ["inProgress", "completed"],
        "in progress, then the terminal state"
    );
    let progress = events
        .iter()
        .rfind(|e| e["method"] == "Browser.downloadProgress")
        .expect("progress event");
    assert_eq!(progress["params"]["receivedBytes"], 9);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn download_events_follow_events_enabled() {
    for (events_enabled, expect_events) in [(false, false), (true, true)] {
        let (mut s, mut rx, id) = page_session();
        let dir = std::env::temp_dir().join(format!(
            "webfold-held-dl-events-{}-{events_enabled}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dispatch(
            &mut s,
            "Browser.setDownloadBehavior",
            json!({
                "behavior": "allow",
                "downloadPath": dir.display().to_string(),
                "eventsEnabled": events_enabled,
            }),
        )
        .await
        .unwrap();
        drain(&mut rx);
        let download = PendingDownload {
            url: "https://a.test/x.bin".to_string(),
            suggested_name: "x.bin".to_string(),
            status: 200,
            headers: Vec::new(),
            body: vec![1, 2, 3],
            expected_bytes: None,
        };
        domains::finish_download(&mut s, id, "1", "L1", download)
            .await
            .unwrap();
        let m = methods(&drain(&mut rx))
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>();
        let sent = m.iter().any(|x| x.starts_with("Browser.download"));
        assert_eq!(sent, expect_events, "eventsEnabled={events_enabled}: {m:?}");
        assert_eq!(std::fs::read(dir.join("x.bin")).unwrap(), vec![1, 2, 3]);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[tokio::test]
async fn short_download_is_canceled_and_not_written() {
    let (mut s, mut rx, id) = page_session();
    let dir = std::env::temp_dir().join(format!("webfold-held-short-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dispatch(
        &mut s,
        "Browser.setDownloadBehavior",
        json!({"behavior": "allow", "downloadPath": dir.display().to_string(), "eventsEnabled": true}),
    )
    .await
    .unwrap();
    drain(&mut rx);
    let download = PendingDownload {
        url: "https://a.test/short.bin".to_string(),
        suggested_name: "short.bin".to_string(),
        status: 200,
        headers: Vec::new(),
        body: vec![7; 10],
        expected_bytes: Some(20),
    };
    domains::finish_download(&mut s, id, "1", "L1", download)
        .await
        .unwrap();
    let events = drain(&mut rx);
    let last = events
        .iter()
        .rfind(|e| e["method"] == "Browser.downloadProgress")
        .expect("progress");
    assert_eq!(last["params"]["state"], "canceled");
    assert!(
        !dir.join("short.bin").exists(),
        "a short body is not written"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn navigation_to_an_attachment_downloads_the_exact_bytes() {
    let body = all_bytes();
    let base = http_fixture(vec![(
        "/bin",
        200,
        vec![
            ("Content-Type", "application/octet-stream"),
            ("Content-Disposition", "attachment; filename=\"blob.bin\""),
        ],
        body.clone(),
    )])
    .await;
    let (mut s, mut rx, _id) = page_session();
    let dir = std::env::temp_dir().join(format!("webfold-e2e-dl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dispatch(
        &mut s,
        "Browser.setDownloadBehavior",
        json!({"behavior": "allow", "downloadPath": dir.display().to_string(), "eventsEnabled": true}),
    )
    .await
    .unwrap();
    dispatch(&mut s, "Page.enable", json!({})).await.unwrap();
    dispatch(
        &mut s,
        "Page.setLifecycleEventsEnabled",
        json!({"enabled": true}),
    )
    .await
    .unwrap();
    drain(&mut rx);

    let reply = dispatch(
        &mut s,
        "Page.navigate",
        json!({ "url": format!("{base}/bin") }),
    )
    .await
    .unwrap();
    assert_eq!(reply["errorText"], "net::ERR_ABORTED", "{reply}");
    assert_eq!(
        std::fs::read(dir.join("blob.bin")).unwrap(),
        body,
        "every byte value arrives unchanged"
    );

    let events = drain(&mut rx);
    let m = methods(&events);
    assert!(
        !m.contains(&"Page.frameNavigated"),
        "a download commits no document: {m:?}"
    );
    assert!(m.contains(&"Browser.downloadWillBegin"));
    assert!(m.contains(&"Page.frameStoppedLoading"));
    assert!(
        lifecycle_names(&events).iter().all(|n| n != "init"),
        "a download sends no init: {:?}",
        lifecycle_names(&events)
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn navigation_to_a_binary_type_downloads_without_an_attachment_header() {
    let body = all_bytes();
    let base = http_fixture(vec![(
        "/zip",
        200,
        vec![("Content-Type", "application/zip")],
        body.clone(),
    )])
    .await;
    let (mut s, mut rx, _id) = page_session();
    let dir = std::env::temp_dir().join(format!("webfold-e2e-zip-{}", std::process::id()));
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
    let reply = dispatch(
        &mut s,
        "Page.navigate",
        json!({ "url": format!("{base}/zip") }),
    )
    .await
    .unwrap();
    assert_eq!(reply["errorText"], "net::ERR_ABORTED");
    assert_eq!(std::fs::read(dir.join("zip")).unwrap(), body);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn structured_json_and_xml_render_while_csv_downloads() {
    let base = http_fixture(vec![
        (
            "/problem",
            200,
            vec![("Content-Type", "application/problem+json")],
            b"{\"type\":\"about:blank\",\"status\":404}".to_vec(),
        ),
        (
            "/csv",
            200,
            vec![("Content-Type", "text/csv")],
            b"a,b\n1,2\n".to_vec(),
        ),
    ])
    .await;
    let (mut s, mut rx, _id) = page_session();
    let dir = std::env::temp_dir().join(format!("webfold-e2e-mime-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dispatch(
        &mut s,
        "Browser.setDownloadBehavior",
        json!({"behavior": "allow", "downloadPath": dir.display().to_string(), "eventsEnabled": true}),
    )
    .await
    .unwrap();
    dispatch(&mut s, "Page.enable", json!({})).await.unwrap();
    drain(&mut rx);

    let reply = dispatch(
        &mut s,
        "Page.navigate",
        json!({"url": format!("{base}/problem")}),
    )
    .await
    .unwrap();
    assert!(
        reply["errorText"].is_null(),
        "application/problem+json renders: {reply}"
    );
    assert!(
        methods(&drain(&mut rx)).contains(&"Page.frameNavigated"),
        "a rendered document commits"
    );

    let reply = dispatch(
        &mut s,
        "Page.navigate",
        json!({"url": format!("{base}/csv")}),
    )
    .await
    .unwrap();
    assert_eq!(
        reply["errorText"], "net::ERR_ABORTED",
        "text/csv downloads: {reply}"
    );
    assert_eq!(
        std::fs::read(dir.join("csv")).unwrap(),
        b"a,b\n1,2\n".to_vec()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_failed_navigation_is_logged_and_sends_no_page_event_without_enable() {
    let (mut s, mut rx, _id) = page_session();
    // Port 1 is closed: the connection is refused.
    let reply = dispatch(
        &mut s,
        "Page.navigate",
        json!({"url": "http://127.0.0.1:1/x"}),
    )
    .await
    .unwrap();
    assert!(
        reply["errorText"]
            .as_str()
            .unwrap_or("")
            .starts_with("net::ERR_"),
        "{reply}"
    );
    let silent = drain(&mut rx);
    assert!(
        !methods(&silent).iter().any(|m| m.starts_with("Page.")),
        "no Page event without Page.enable: {:?}",
        methods(&silent)
    );

    dispatch(&mut s, "Log.enable", json!({})).await.unwrap();
    drain(&mut rx);
    dispatch(&mut s, "Page.enable", json!({})).await.unwrap();
    drain(&mut rx);
    let reply = dispatch(
        &mut s,
        "Page.navigate",
        json!({"url": "http://127.0.0.1:1/y"}),
    )
    .await
    .unwrap();
    let text = reply["errorText"].as_str().unwrap_or("").to_string();
    let events = drain(&mut rx);
    let logged = events
        .iter()
        .find(|e| e["method"] == "Log.entryAdded")
        .expect("the failed load is logged while Log is enabled");
    assert_eq!(logged["params"]["entry"]["source"], "network");
    assert_eq!(
        logged["params"]["entry"]["text"],
        format!("Failed to load resource: {text}")
    );
    assert!(methods(&events).contains(&"Page.frameStoppedLoading"));
}

#[tokio::test]
async fn set_document_content_starts_loading_only_with_page_enable() {
    let (mut s, mut rx, id) = page_session();
    s.page_state(id).loader_id = "L1".to_string();
    dispatch(
        &mut s,
        "Page.setDocumentContent",
        json!({"frameId": id.to_string(), "html": "<p>x</p>"}),
    )
    .await
    .unwrap();
    assert!(
        !methods(&drain(&mut rx))
            .iter()
            .any(|m| m.starts_with("Page.")),
        "no Page event without Page.enable"
    );
    dispatch(&mut s, "Page.enable", json!({})).await.unwrap();
    dispatch(
        &mut s,
        "Page.setDocumentContent",
        json!({"frameId": id.to_string(), "html": "<p>y</p>"}),
    )
    .await
    .unwrap();
    assert!(methods(&drain(&mut rx)).contains(&"Page.frameStartedLoading"));
}

#[tokio::test]
async fn performance_reports_the_document_it_measures() {
    let (mut s, _rx, id) = page_session();
    s.engine
        .lock()
        .await
        .set_page_html(
            id,
            "<html><head></head><body><div><p>hello</p><input></div></body></html>",
            "https://a.test/",
        )
        .unwrap();
    dispatch(&mut s, "Performance.enable", json!({}))
        .await
        .unwrap();
    let got = dispatch(&mut s, "Performance.getMetrics", json!({}))
        .await
        .unwrap();
    let value = |name: &str| -> f64 {
        got["metrics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["name"] == name)
            .unwrap_or_else(|| panic!("{name} missing"))["value"]
            .as_f64()
            .unwrap()
    };
    // The document, html, head, body, div, p, input, and the text "hello".
    assert!(value("Nodes") >= 8.0, "Nodes = {}", value("Nodes"));
    assert_eq!(value("Frames"), 1.0);
    assert_eq!(value("Documents"), 1.0);
    assert_metric_order(&got, "a loaded document");
    let used = value("JSHeapUsedSize");
    let total = value("JSHeapTotalSize");
    assert!(used > 0.0 && total >= used, "heap {used} / {total}");
    assert_eq!(total % (1024.0 * 1024.0), 0.0);
}

#[test]
fn heap_estimate_grows_with_the_document_and_totals_whole_mebibytes() {
    let (used, total) = domains::heap_estimate(8, 1, 100);
    assert!(used > 0 && total >= used);
    assert_eq!(total % (1024 * 1024), 0);
    let (more, _) = domains::heap_estimate(80, 10, 100);
    assert!(more > used);
}

#[test]
fn window_focus_listeners_run_on_emulation_and_front_changes() {
    // Registered through the synchronous evaluator, as a page's own script registers it (the
    // async path lifts the listener's body, which an event does not run as a statement list).
    let (mut s, _rx, first) = page_session();
    {
        let mut engine = s.engine.blocking_lock();
        engine
            .set_page_html(
                first,
                r#"<html><body><button id="btn">Go</button><main id="out">Idle</main></body></html>"#,
                "https://a.test/",
            )
            .unwrap();
        engine
            .evaluate(
                first,
                r##"window.addEventListener("focus", function(){ document.querySelector("#out").textContent = "focused" }); window.addEventListener("blur", function(){ document.querySelector("#out").textContent = "blurred" })"##,
            )
            .unwrap();
    }
    // The text of #out, read from the document tree the page's script leaves behind.
    let read = |s: &Session| {
        s.engine
            .blocking_lock()
            .with_document(first, |doc| {
                let out = doc
                    .elements
                    .iter()
                    .find(|el| el.attr("id") == Some("out"))
                    .expect("#out");
                out.node
                    .children
                    .iter()
                    .filter_map(|c| match c {
                        crate::dom::ChildRef::Text(i) => Some(doc.nodes[*i].node_value.clone()),
                        crate::dom::ChildRef::Element(_) => None,
                    })
                    .collect::<String>()
            })
            .unwrap()
    };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    assert_eq!(read(&s), "Idle", "no focus event before the change");
    rt.block_on(dispatch(
        &mut s,
        "Emulation.setFocusEmulationEnabled",
        json!({"enabled": true}),
    ))
    .unwrap();
    assert_eq!(
        read(&s),
        "focused",
        "emulated focus fires the window focus listener"
    );
    rt.block_on(dispatch(
        &mut s,
        "Emulation.setFocusEmulationEnabled",
        json!({"enabled": false}),
    ))
    .unwrap();
    assert_eq!(
        read(&s),
        "blurred",
        "losing the emulated focus fires the window blur listener"
    );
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
        .filter(|e| {
            e["method"] == "Audits.issueAdded"
                && e["params"]["issue"]["code"] == "MixedContentIssue"
        })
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

#[tokio::test]
async fn document_cookie_writes_follow_the_cookie_rules() {
    let (mut s, _rx, id) = page_session();
    {
        let mut eng = s.engine.lock().await;
        eng.set_page_html(id, "<html><body></body></html>", "https://x.test/")
            .unwrap();
        // A plain write is stored; SameSite=None without Secure is excluded; HttpOnly is ignored
        // in a script write, so the cookie stays visible to document.cookie.
        eng.evaluate_async(
            id,
            r#"document.cookie = "plain=1; path=/";
               document.cookie = "tagged=2; SameSite=None";
               document.cookie = "kept=3; HttpOnly";
               0"#,
        )
        .await
        .unwrap();
    }
    crate::cdp::network::sync_document_cookies(&mut s, id).await;
    let ctx = s.context_of(id);
    let visible = s.contexts[&ctx].cookies.document_visible("https://x.test/");
    let has = |name: &str, value: &str| visible.iter().any(|(n, v)| n == name && v == value);
    assert!(has("plain", "1"), "a plain write is stored: {visible:?}");
    assert!(
        has("kept", "3"),
        "HttpOnly is ignored in a script write: {visible:?}"
    );
    assert!(
        !visible.iter().any(|(n, _)| n == "tagged"),
        "SameSite=None without Secure is excluded: {visible:?}"
    );
}

#[tokio::test]
async fn document_has_focus_follows_focus_emulation_on_the_evaluate_path() {
    let (mut s, _rx, _id) = page_session();
    // Two targets: the one created last is the front page, so the first one is in the background.
    let a = dispatch(&mut s, "Target.createTarget", json!({"url": ""}))
        .await
        .unwrap();
    dispatch(&mut s, "Target.createTarget", json!({"url": ""}))
        .await
        .unwrap();
    let first: u64 = a["targetId"].as_str().unwrap().parse().unwrap();
    s.engine
        .lock()
        .await
        .set_page_html(first, "<p>x</p>", "https://a.test/")
        .unwrap();
    s.target_id = Some(first.to_string());
    let has_focus = |s: &Session| {
        let engine = s.engine.clone();
        async move {
            let mut engine = engine.lock().await;
            engine
                .evaluate_async(first, "document.hasFocus()")
                .await
                .unwrap()
        }
    };
    assert_eq!(has_focus(&s).await, crate::substrate::Value::Bool(false));
    dispatch(
        &mut s,
        "Emulation.setFocusEmulationEnabled",
        json!({"enabled": true}),
    )
    .await
    .unwrap();
    assert_eq!(has_focus(&s).await, crate::substrate::Value::Bool(true));
}

/// A click on a link: mousePressed then mouseReleased at the centre of `selector`'s box.
async fn click_selector(s: &mut Session, selector: &str) {
    let (cx, cy) = center_of(s, selector).await;
    for kind in ["mousePressed", "mouseReleased"] {
        dispatch(
            s,
            "Input.dispatchMouseEvent",
            json!({"type": kind, "button": "left", "x": cx, "y": cy}),
        )
        .await
        .unwrap();
    }
}

/// A page session whose downloads are allowed into `dir` with events, its page loaded from
/// `page_url` through `Page.navigate`.
async fn download_page(
    page_url: &str,
    dir: &std::path::Path,
) -> (Session, mpsc::UnboundedReceiver<Value>, u64) {
    let (mut s, mut rx, id) = page_session();
    dispatch(
        &mut s,
        "Browser.setDownloadBehavior",
        json!({"behavior": "allow", "downloadPath": dir.display().to_string(), "eventsEnabled": true}),
    )
    .await
    .unwrap();
    dispatch(&mut s, "Page.enable", json!({})).await.unwrap();
    dispatch(&mut s, "Page.navigate", json!({ "url": page_url }))
        .await
        .unwrap();
    drain(&mut rx);
    (s, rx, id)
}

#[tokio::test]
async fn same_origin_download_attribute_downloads_the_link_and_keeps_the_page() {
    let body = b"report bytes\n\x00\xff".to_vec();
    let base = http_fixture(vec![
        (
            "/index.html",
            200,
            vec![("Content-Type", "text/html")],
            br#"<html><body><a id="dl" href="/report.txt" download="r.txt">report</a></body></html>"#
                .to_vec(),
        ),
        (
            "/report.txt",
            200,
            vec![("Content-Type", "text/plain")],
            body.clone(),
        ),
    ])
    .await;
    let dir = std::env::temp_dir().join(format!("webfold-attr-dl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let page = format!("{base}/index.html");
    let (mut s, mut rx, id) = download_page(&page, &dir).await;

    click_selector(&mut s, "#dl").await;

    assert_eq!(
        std::fs::read(dir.join("r.txt")).unwrap(),
        body,
        "the link's response is written under its download name, byte for byte"
    );
    let events = drain(&mut rx);
    let m = methods(&events);
    assert!(!m.contains(&"Page.frameNavigated"), "no document: {m:?}");
    assert!(
        lifecycle_names(&events).iter().all(|n| n != "init"),
        "no document lifecycle: {:?}",
        lifecycle_names(&events)
    );
    let will = events
        .iter()
        .find(|e| e["method"] == "Browser.downloadWillBegin")
        .expect("downloadWillBegin");
    assert_eq!(will["params"]["suggestedFilename"], "r.txt");
    assert_eq!(will["params"]["url"], format!("{base}/report.txt"));
    let last = events
        .iter()
        .rfind(|e| e["method"] == "Browser.downloadProgress")
        .expect("downloadProgress");
    assert_eq!(last["params"]["state"], "completed");
    let engine = s.engine.lock().await;
    assert_eq!(
        engine.page_url(id),
        Some(page.as_str()),
        "the page URL is unchanged"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn cross_origin_download_attribute_is_not_honoured_and_navigates() {
    let other = http_fixture(vec![(
        "/report.txt",
        200,
        vec![("Content-Type", "text/plain")],
        b"other site".to_vec(),
    )])
    .await;
    let base = http_fixture(vec![(
        "/index.html",
        200,
        vec![("Content-Type", "text/html")],
        format!(
            r#"<html><body><a id="dl" href="{other}/report.txt" download="r.txt">report</a></body></html>"#
        )
        .into_bytes(),
    )])
    .await;
    let dir = std::env::temp_dir().join(format!("webfold-xorigin-dl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (mut s, mut rx, id) = download_page(&format!("{base}/index.html"), &dir).await;

    click_selector(&mut s, "#dl").await;

    let events = drain(&mut rx);
    assert!(
        !methods(&events).contains(&"Browser.downloadWillBegin"),
        "a cross-origin download attribute is not honoured"
    );
    assert!(!dir.join("r.txt").exists(), "nothing is written");
    let engine = s.engine.lock().await;
    assert_eq!(
        engine.page_url(id),
        Some(format!("{other}/report.txt").as_str()),
        "the link navigates the page"
    );
    let _ = std::fs::remove_dir_all(dir);
}

// ─────────────────────────── review regressions (PR #93) ───────────────────────────

/// Standard base64, for `Fetch.fulfillRequest` bodies.
fn b64(bytes: &[u8]) -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, &b)| acc | (u32::from(b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(CHARS[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// `Page.navigate` to `url` with `Fetch` enabled: the request pauses; its `Fetch` request id.
async fn navigate_paused(
    s: &mut Session,
    rx: &mut mpsc::UnboundedReceiver<Value>,
    url: &str,
) -> String {
    dispatch(s, "Fetch.enable", json!({})).await.unwrap();
    dispatch(s, "Page.navigate", json!({ "url": url }))
        .await
        .unwrap();
    s.defer_response = false;
    let events = drain(rx);
    events
        .iter()
        .find(|e| e["method"] == "Fetch.requestPaused")
        .and_then(|e| e["params"]["requestId"].as_str())
        .expect("the navigation pauses")
        .to_string()
}

/// Fulfill paused request `request_id` with `headers` and `body`.
async fn fulfill(s: &mut Session, request_id: &str, headers: &[(&str, &str)], body: &[u8]) {
    let headers: Vec<Value> = headers
        .iter()
        .map(|(n, v)| json!({"name": n, "value": v}))
        .collect();
    dispatch(
        s,
        "Fetch.fulfillRequest",
        json!({"requestId": request_id, "responseCode": 200, "responseHeaders": headers, "body": b64(body)}),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn an_engine_outside_the_cdp_server_renders_an_attachment() {
    // A CDP server in the same process captures downloads on its own engine only.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server = tokio::spawn(crate::cdp::serve_listener(Engine::new(), listener));
    tokio::time::sleep(Duration::from_millis(50)).await;
    let base = http_fixture(vec![(
        "/report.csv",
        200,
        vec![
            ("Content-Type", "text/csv"),
            ("Content-Disposition", "attachment; filename=\"r.csv\""),
        ],
        b"name,count\nalpha,1\n".to_vec(),
    )])
    .await;
    let mut eng = Engine::new();
    let id = eng.new_page("about:blank");
    let out = eng
        .goto_async(id, &format!("{base}/report.csv"))
        .await
        .unwrap();
    server.abort();
    assert!(
        eng.take_download(id).is_none(),
        "a plain engine captures no download"
    );
    assert!(out.contains("alpha"), "the response is rendered: {out:?}");
}

#[tokio::test]
async fn lifecycle_replay_skips_a_navigation_paused_at_interception() {
    let (mut s, mut rx, id) = page_session();
    emit_load_events(&mut s, id, "https://a.test/", "L1", LoadKind::NewDocument);
    let pending = navigate_paused(&mut s, &mut rx, "http://b.test/").await;
    assert!(!pending.is_empty());
    dispatch(
        &mut s,
        "Page.setLifecycleEventsEnabled",
        json!({"enabled": true}),
    )
    .await
    .unwrap();
    let replay: Vec<Value> = drain(&mut rx)
        .into_iter()
        .filter(|e| e["method"] == "Page.lifecycleEvent")
        .collect();
    assert!(!replay.is_empty(), "the committed document is replayed");
    for e in &replay {
        assert_eq!(
            e["params"]["loaderId"], "L1",
            "replayed for the committed loader, not the paused one: {e}"
        );
    }
}

#[tokio::test]
async fn a_fulfilled_attachment_downloads_the_exact_bytes() {
    let (mut s, mut rx, _id) = page_session();
    let dir = std::env::temp_dir().join(format!("webfold-fulfill-dl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dispatch(
        &mut s,
        "Browser.setDownloadBehavior",
        json!({"behavior": "allow", "downloadPath": dir.display().to_string(), "eventsEnabled": true}),
    )
    .await
    .unwrap();
    dispatch(&mut s, "Page.enable", json!({})).await.unwrap();
    let request = navigate_paused(&mut s, &mut rx, "http://a.test/file").await;
    let body = all_bytes();
    fulfill(
        &mut s,
        &request,
        &[
            ("Content-Type", "application/octet-stream"),
            ("Content-Disposition", "attachment; filename=\"f.bin\""),
        ],
        &body,
    )
    .await;
    let events = drain(&mut rx);
    let m = methods(&events);
    assert!(m.contains(&"Browser.downloadWillBegin"), "{m:?}");
    assert!(!m.contains(&"Page.frameNavigated"), "no document: {m:?}");
    assert_eq!(
        std::fs::read(dir.join("f.bin")).unwrap(),
        body,
        "every byte value arrives unchanged"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_clicked_link_that_downloads_adds_no_history_entry() {
    let base = http_fixture(vec![
        (
            "/index.html",
            200,
            vec![("Content-Type", "text/html")],
            br#"<html><body><a id="l" href="/a.csv">csv</a></body></html>"#.to_vec(),
        ),
        (
            "/a.csv",
            200,
            vec![
                ("Content-Type", "text/csv"),
                ("Content-Disposition", "attachment; filename=\"a.csv\""),
            ],
            b"x,y\n".to_vec(),
        ),
    ])
    .await;
    let dir = std::env::temp_dir().join(format!("webfold-click-dl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let page = format!("{base}/index.html");
    let (mut s, mut rx, id) = download_page(&page, &dir).await;
    let before = s.engine.lock().await.page_history(id).unwrap();

    click_selector(&mut s, "#l").await;

    assert!(methods(&drain(&mut rx)).contains(&"Browser.downloadWillBegin"));
    let after = s.engine.lock().await.page_history(id).unwrap();
    assert_eq!(after, before, "a download is not a history entry");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn set_cookies_checks_each_cookie_against_its_own_url() {
    let (mut s, _rx, _id) = page_session();
    dispatch(
        &mut s,
        "Network.setCookies",
        json!({"cookies": [
            {"name": "insecure", "value": "1", "url": "http://x.test/", "secure": true},
            {"name": "secure", "value": "2", "url": "https://x.test/", "secure": true},
        ]}),
    )
    .await
    .unwrap();
    let all = dispatch(&mut s, "Network.getAllCookies", json!({}))
        .await
        .unwrap();
    let names: Vec<&str> = all["cookies"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["name"].as_str())
        .collect();
    assert_eq!(
        names,
        ["secure"],
        "a Secure cookie for an http url is excluded"
    );
}

#[tokio::test]
async fn closing_the_front_target_promotes_a_survivor_without_stale_state() {
    let (mut s, _rx, _id) = page_session();
    let a = dispatch(&mut s, "Target.createTarget", json!({"url": ""}))
        .await
        .unwrap();
    let b = dispatch(&mut s, "Target.createTarget", json!({"url": ""}))
        .await
        .unwrap();
    let a = a["targetId"].as_str().unwrap().to_string();
    let b = b["targetId"].as_str().unwrap().to_string();
    assert_eq!(s.active_target.as_deref(), Some(b.as_str()));
    dispatch(&mut s, "Target.closeTarget", json!({ "targetId": b }))
        .await
        .unwrap();
    assert_eq!(
        s.active_target.as_deref(),
        Some(a.as_str()),
        "the surviving target is in front"
    );
    let closed: u64 = b.parse().unwrap();
    assert!(
        !s.pages.contains_key(&closed),
        "the closed target's state is not recreated"
    );
    let survivor: u64 = a.parse().unwrap();
    assert!(domains::page_has_focus(&mut s, survivor));
}

#[tokio::test]
async fn browser_commands_are_not_charged_to_the_last_page() {
    let (mut s, _rx, id) = page_session();
    let sid = session_id_for(&id.to_string());
    let mut others = Vec::new();
    for _ in 0..20 {
        let r = dispatch(&mut s, "Target.createTarget", json!({"url": ""}))
            .await
            .unwrap();
        others.push(r["targetId"].as_str().unwrap().to_string());
    }
    // The last page addressed through its session is `id`.
    handle_message(
        &mut s,
        &json!({"id": 1, "method": "Performance.enable", "params": {}, "sessionId": sid})
            .to_string(),
    )
    .await;
    let before = s.page_state(id).perf.task_us;
    for (n, t) in others.iter().enumerate() {
        handle_message(
            &mut s,
            &json!({"id": 10 + n, "method": "Target.closeTarget", "params": {"targetId": t}})
                .to_string(),
        )
        .await;
    }
    assert_eq!(
        s.page_state(id).perf.task_us,
        before,
        "browser-scoped commands are charged to no page"
    );
}

#[tokio::test]
async fn an_honoured_data_link_downloads_its_decoded_bytes() {
    let base = http_fixture(vec![(
        "/index.html",
        200,
        vec![("Content-Type", "text/html")],
        br#"<html><body><a id="d" href="data:text/plain;base64,aGkgdGhlcmU=" download="hi.txt">hi</a></body></html>"#
            .to_vec(),
    )])
    .await;
    let dir = std::env::temp_dir().join(format!("webfold-data-dl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let page = format!("{base}/index.html");
    let (mut s, mut rx, id) = download_page(&page, &dir).await;

    click_selector(&mut s, "#d").await;

    assert_eq!(std::fs::read(dir.join("hi.txt")).unwrap(), b"hi there");
    let events = drain(&mut rx);
    let will = events
        .iter()
        .find(|e| e["method"] == "Browser.downloadWillBegin")
        .expect("downloadWillBegin");
    assert_eq!(will["params"]["suggestedFilename"], "hi.txt");
    assert_eq!(
        s.engine.lock().await.page_url(id),
        Some(page.as_str()),
        "the page keeps its document"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn replaced_content_is_audited_for_mixed_content() {
    let (mut s, mut rx, id) = page_session();
    s.engine
        .lock()
        .await
        .set_page_html(id, "<p>clean</p>", "https://a.test/")
        .unwrap();
    dispatch(&mut s, "Audits.enable", json!({})).await.unwrap();
    // The first content of this loader is audited (nothing to report).
    dispatch(
        &mut s,
        "Page.setDocumentContent",
        json!({"frameId": id.to_string(), "html": "<p>clean</p>"}),
    )
    .await
    .unwrap();
    drain(&mut rx);
    dispatch(
        &mut s,
        "Page.setDocumentContent",
        json!({"frameId": id.to_string(), "html": "<img src=\"http://img.test/a.png\">"}),
    )
    .await
    .unwrap();
    let issues = drain(&mut rx)
        .into_iter()
        .filter(|e| {
            e["method"] == "Audits.issueAdded"
                && e["params"]["issue"]["code"] == "MixedContentIssue"
        })
        .count();
    assert_eq!(issues, 1, "the replaced content is audited");
}

#[tokio::test]
async fn a_queued_document_cookie_write_stays_on_the_page_that_made_it() {
    let (mut s, mut rx, id) = page_session();
    let html = [("Content-Type", "text/html")];
    let a = navigate_paused(&mut s, &mut rx, "http://a.test/").await;
    fulfill(&mut s, &a, &html, b"<p>a</p>").await;
    dispatch(
        &mut s,
        "Runtime.evaluate",
        json!({"expression": "document.cookie = 'planted=1; path=/'"}),
    )
    .await
    .unwrap();
    let b = navigate_paused(&mut s, &mut rx, "http://b.test/").await;
    fulfill(&mut s, &b, &html, b"<p>b</p>").await;
    let ctx = s.context_of(id);
    let jar = &s.contexts[&ctx].cookies;
    assert!(
        jar.document_visible("http://b.test/").is_empty(),
        "nothing is planted on the destination: {:?}",
        jar.document_visible("http://b.test/")
    );
    assert!(
        jar.document_visible("http://a.test/")
            .iter()
            .any(|(n, v)| n == "planted" && v == "1"),
        "the write is the source page's cookie"
    );
}

/// An HTTP/1.1 server that keeps connections open and ignores `Connection: close` in the request, as some do. It runs on
/// threads: a page request blocks the test's runtime thread while it waits, so a server task there could never answer.
fn keep_alive_fixture() -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("addr"));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            std::thread::spawn(move || {
                let mut pending = Vec::new();
                let mut buf = [0u8; 1024];
                loop {
                    while let Some(end) = pending.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&pending[..end]).into_owned();
                        pending.drain(..end + 4);
                        let (ctype, body) = if head.starts_with("GET /api ") {
                            ("application/json", r#"{"answer":42}"#)
                        } else {
                            (
                                "text/html",
                                "<!doctype html><title>loading</title><script>fetch('/api').then(function(r){return r.json()}).then(function(d){document.title='got'+d.answer}).catch(function(e){document.title='failed:'+e})</script>",
                            )
                        };
                        let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                        if stream.write_all(reply.as_bytes()).is_err() {
                            return;
                        }
                    }
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => pending.extend_from_slice(&buf[..n]),
                    }
                }
            });
        }
    });
    base
}

#[tokio::test]
async fn page_requests_complete_against_a_server_that_keeps_connections_alive() {
    let base = keep_alive_fixture();
    let (mut s, _rx, id) = page_session();
    s.target_id = Some(id.to_string());
    for round in 0..3 {
        dispatch(
            &mut s,
            "Page.navigate",
            json!({"url": format!("{base}/app{round}")}),
        )
        .await
        .unwrap();
        let mut title = String::new();
        for _ in 0..200 {
            let r = dispatch(
                &mut s,
                "Runtime.evaluate",
                json!({"expression": "document.title", "returnByValue": true}),
            )
            .await
            .unwrap();
            title = r["result"]["value"].as_str().unwrap_or("").to_string();
            if title != "loading" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(title, "got42", "round {round}");
    }
}
