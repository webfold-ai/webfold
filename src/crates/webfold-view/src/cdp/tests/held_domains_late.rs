use super::*;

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
