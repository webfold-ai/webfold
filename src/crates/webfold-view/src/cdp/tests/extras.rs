//! The methods in `cdp/extras.rs`, driven through `dispatch` like a client would.

use super::*;

async fn page_with(html: &str) -> Session {
    let (event_tx, _rx) = mpsc::unbounded_channel();
    let mut eng = Engine::new();
    let id = eng.new_page("about:blank");
    eng.set_page_html(id, html, "http://t.test/").unwrap();
    let mut s = Session::new(Arc::new(Mutex::new(eng)), event_tx);
    s.target_id = Some(id.to_string());
    s
}

async fn call(s: &mut Session, m: &str, p: Value) -> Value {
    dispatch(s, m, p)
        .await
        .unwrap_or_else(|e| panic!("{m}: {e:?}"))
}

async fn html(s: &mut Session, n: Value) -> String {
    call(s, "DOM.getOuterHTML", json!({"nodeId": n})).await["outerHTML"]
        .as_str()
        .unwrap()
        .to_string()
}

async fn node(s: &mut Session, selector: &str) -> Value {
    let d = call(s, "DOM.getDocument", json!({"depth": 0})).await;
    let q = call(
        s,
        "DOM.querySelector",
        json!({"nodeId": d["root"]["nodeId"], "selector": selector}),
    )
    .await;
    q["nodeId"].clone()
}

#[tokio::test]
async fn dom_attributes_can_be_set_removed_and_set_from_text() {
    let mut s = page_with("<html><body><p id=t>x</p></body></html>").await;
    let n = node(&mut s, "#t").await;
    call(
        &mut s,
        "DOM.setAttributeValue",
        json!({"nodeId": n, "name": "data-m", "value": "1"}),
    )
    .await;
    call(
        &mut s,
        "DOM.setAttributesAsText",
        json!({"nodeId": n, "text": "data-y=\"7\" hidden k='v w'"}),
    )
    .await;
    let a = call(&mut s, "DOM.getAttributes", json!({"nodeId": n})).await["attributes"].clone();
    let flat: Vec<&str> = a
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap())
        .collect();
    for want in ["data-m", "1", "data-y", "7", "hidden", "k", "v w"] {
        assert!(flat.contains(&want), "{want} in {flat:?}");
    }
    call(
        &mut s,
        "DOM.removeAttribute",
        json!({"nodeId": n, "name": "data-m"}),
    )
    .await;
    let a = call(&mut s, "DOM.getAttributes", json!({"nodeId": n})).await["attributes"].clone();
    assert!(!a.to_string().contains("data-m"));
}

#[tokio::test]
async fn dom_nodes_can_be_removed_moved_renamed_and_replaced() {
    let mut s = page_with("<html><body><div id=a><span id=s>one</span></div><div id=b></div><p id=p>hi</p></body></html>").await;
    let (a, b, sp, p) = (
        node(&mut s, "#a").await,
        node(&mut s, "#b").await,
        node(&mut s, "#s").await,
        node(&mut s, "#p").await,
    );
    call(
        &mut s,
        "DOM.moveTo",
        json!({"nodeId": sp, "targetNodeId": b}),
    )
    .await;
    assert!(!html(&mut s, a.clone()).await.contains("<span"));
    assert!(html(&mut s, b.clone()).await.contains("<span"));
    call(
        &mut s,
        "DOM.setNodeName",
        json!({"nodeId": p, "name": "section"}),
    )
    .await;
    assert!(html(&mut s, p.clone()).await.starts_with("<section"));
    call(
        &mut s,
        "DOM.setOuterHTML",
        json!({"nodeId": b, "outerHTML": "<div id=\"b\">edited</div>"}),
    )
    .await;
    let b2 = node(&mut s, "#b").await;
    assert!(html(&mut s, b2).await.contains("edited"));
    call(&mut s, "DOM.removeNode", json!({"nodeId": a})).await;
    let d = call(&mut s, "DOM.getDocument", json!({"depth": 0})).await;
    let gone = dispatch(
        &mut s,
        "DOM.querySelector",
        json!({"nodeId": d["root"]["nodeId"], "selector": "#a"}),
    )
    .await
    .unwrap();
    assert!(
        gone["nodeId"] == 0 || gone["nodeId"].is_null(),
        "removed node is not found: {gone}"
    );
}

#[tokio::test]
async fn dom_attribute_events_follow_dom_enable() {
    let (event_tx, mut rx) = mpsc::unbounded_channel();
    let mut eng = Engine::new();
    let id = eng.new_page("about:blank");
    eng.set_page_html(
        id,
        "<html><body><p id=t>x</p></body></html>",
        "http://t.test/",
    )
    .unwrap();
    let mut s = Session::new(Arc::new(Mutex::new(eng)), event_tx);
    s.target_id = Some(id.to_string());
    call(&mut s, "DOM.enable", json!({})).await;
    let n = node(&mut s, "#t").await;
    call(
        &mut s,
        "DOM.setAttributeValue",
        json!({"nodeId": n, "name": "data-m", "value": "1"}),
    )
    .await;
    let mut seen = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        seen.push(ev["method"].as_str().unwrap_or("").to_string());
    }
    assert!(
        seen.contains(&"DOM.attributeModified".to_string()),
        "{seen:?}"
    );
}

#[tokio::test]
async fn runtime_script_promise_and_scope_methods() {
    let mut s = page_with("<html><body></body></html>").await;
    let c = call(
        &mut s,
        "Runtime.compileScript",
        json!({"expression": "21 + 21", "persistScript": true}),
    )
    .await;
    let r = call(
        &mut s,
        "Runtime.runScript",
        json!({"scriptId": c["scriptId"], "returnByValue": true}),
    )
    .await;
    assert_eq!(r["result"]["value"], 42);
    let p = call(
        &mut s,
        "Runtime.evaluate",
        json!({"expression": "({a: 7})"}),
    )
    .await;
    let w = call(
        &mut s,
        "Runtime.awaitPromise",
        json!({"promiseObjectId": p["result"]["objectId"], "returnByValue": true}),
    )
    .await;
    assert_eq!(w["result"]["value"]["a"], 7);
    call(
        &mut s,
        "Runtime.evaluate",
        json!({"expression": "var kept = 3"}),
    )
    .await;
    let names = call(&mut s, "Runtime.globalLexicalScopeNames", json!({})).await;
    assert!(names["names"].to_string().contains("kept"));
    assert!(
        dispatch(&mut s, "Runtime.runScript", json!({"scriptId": "nope"}))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn dom_storage_search_history_and_browser_methods() {
    let mut s = page_with(
        "<html><head><title>T</title></head><body>\n<p>CDP Core Fixture</p>\n</body></html>",
    )
    .await;
    let id = json!({"isLocalStorage": true, "securityOrigin": "http://t.test"});
    call(
        &mut s,
        "DOMStorage.setDOMStorageItem",
        json!({"storageId": id, "key": "k", "value": "v"}),
    )
    .await;
    let items = call(
        &mut s,
        "DOMStorage.getDOMStorageItems",
        json!({"storageId": id}),
    )
    .await;
    assert_eq!(items["entries"], json!([["k", "v"]]));
    call(
        &mut s,
        "DOMStorage.removeDOMStorageItem",
        json!({"storageId": id, "key": "k"}),
    )
    .await;
    assert_eq!(
        call(
            &mut s,
            "DOMStorage.getDOMStorageItems",
            json!({"storageId": id})
        )
        .await["entries"],
        json!([])
    );

    let hits = call(
        &mut s,
        "Page.searchInResource",
        json!({"query": "core fixture", "url": "x", "frameId": "1"}),
    )
    .await;
    assert_eq!(hits["result"].as_array().unwrap().len(), 1);
    assert!(call(&mut s, "Page.searchInResource", json!({"query": "Core", "caseSensitive": true, "isRegex": true, "url": "x", "frameId": "1"}))
        .await["result"].as_array().unwrap().len() == 1);

    call(&mut s, "Page.resetNavigationHistory", json!({})).await;
    let h = call(&mut s, "Page.getNavigationHistory", json!({})).await;
    assert_eq!(h["currentIndex"], 0);
    assert_eq!(h["entries"].as_array().unwrap().len(), 1);

    let d = call(&mut s, "Schema.getDomains", json!({})).await;
    assert!(d["domains"].to_string().contains("\"DOM\""));
    assert!(call(&mut s, "Browser.getBrowserCommandLine", json!({})).await["arguments"].is_array());
    call(&mut s, "Browser.setPermission", json!({"permission": {"name": "geolocation"}, "setting": "granted", "origin": "http://t.test"})).await;
    assert!(dispatch(
        &mut s,
        "Browser.setPermission",
        json!({"permission": {"name": "geolocation"}, "setting": "maybe"})
    )
    .await
    .is_err());
}

#[tokio::test]
async fn browser_target_sessions_and_page_close() {
    let (event_tx, _rx) = mpsc::unbounded_channel();
    let mut s = Session::new(Arc::new(Mutex::new(Engine::new())), event_tx);
    let a = call(&mut s, "Target.attachToBrowserTarget", json!({})).await;
    let sid = a["sessionId"].as_str().unwrap().to_string();
    call(&mut s, "Target.detachFromTarget", json!({"sessionId": sid})).await;
    let t = call(&mut s, "Target.createTarget", json!({"url": "about:blank"})).await;
    s.target_id = Some(t["targetId"].as_str().unwrap().to_string());
    call(&mut s, "Page.close", json!({})).await;
    let targets = call(&mut s, "Target.getTargets", json!({})).await;
    assert_eq!(targets["targetInfos"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn debugging_and_profiling_domains_answer_with_valid_empty_shapes() {
    let mut s = page_with("<html><body></body></html>").await;
    for m in [
        "Debugger.disable",
        "Profiler.disable",
        "DOM.disable",
        "Security.disable",
        "Log.clear",
        "Emulation.setCPUThrottlingRate",
        "DOMDebugger.setXHRBreakpoint",
        "Input.cancelDragging",
    ] {
        call(&mut s, m, json!({})).await;
    }
    assert!(
        dispatch(&mut s, "Profiler.stop", json!({})).await.is_err(),
        "stopping a profile that was not started is an error"
    );
    call(&mut s, "Profiler.start", json!({})).await;
    call(&mut s, "Runtime.evaluate", json!({"expression": "(function hot(){var n=0;for(var i=0;i<5000;i++){n+=i;}return n;})()"})).await;
    let profile = call(&mut s, "Profiler.stop", json!({})).await["profile"].clone();
    assert!(
        profile["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["callFrame"]["functionName"] == "hot"),
        "the profile names the function that ran"
    );
    assert_eq!(
        profile["samples"].as_array().unwrap().len(),
        profile["timeDeltas"].as_array().unwrap().len()
    );
    assert_eq!(
        call(&mut s, "Profiler.takePreciseCoverage", json!({})).await["result"],
        json!([])
    );
    assert!(
        call(&mut s, "Profiler.startPreciseCoverage", json!({})).await["timestamp"].is_number()
    );
    assert!(call(
        &mut s,
        "Debugger.setBreakpointByUrl",
        json!({"lineNumber": 3, "url": "u"})
    )
    .await["breakpointId"]
        .is_string());
    // an object that is not held is an error, as in Chrome
    assert!(dispatch(
        &mut s,
        "DOMDebugger.getEventListeners",
        json!({"objectId": "x"})
    )
    .await
    .is_err());
}

#[tokio::test]
async fn a_script_element_runs_when_it_is_inserted() {
    let mut s = page_with("<html><body></body></html>").await;
    s.engine
        .lock()
        .await
        .set_bypass_csp(s.target_id.as_deref().unwrap().parse().unwrap(), false);
    // an element script runs when it is inserted
    call(&mut s, "Runtime.evaluate", json!({"expression": "var e=document.createElement('script'); e.text='window.__ran=1'; document.body.appendChild(e);"})).await;
    let r = call(
        &mut s,
        "Runtime.evaluate",
        json!({"expression": "window.__ran", "returnByValue": true}),
    )
    .await;
    assert_eq!(r["result"]["value"], 1);
}

#[tokio::test]
async fn a_promise_is_returned_as_a_promise_object_unless_awaited() {
    let mut s = page_with("<html><body></body></html>").await;
    let p = call(
        &mut s,
        "Runtime.evaluate",
        json!({"expression": "Promise.resolve(7)"}),
    )
    .await;
    assert_eq!(p["result"]["subtype"], "promise");
    let id = p["result"]["objectId"].as_str().unwrap().to_string();
    let v = call(
        &mut s,
        "Runtime.awaitPromise",
        json!({"promiseObjectId": id, "returnByValue": true}),
    )
    .await;
    assert_eq!(v["result"]["value"], 7);
    let awaited = call(
        &mut s,
        "Runtime.evaluate",
        json!({"expression": "Promise.resolve(8)", "awaitPromise": true, "returnByValue": true}),
    )
    .await;
    assert_eq!(awaited["result"]["value"], 8);
}

#[tokio::test]
async fn document_write_replaces_the_document_on_close() {
    let mut s = page_with("<html><body><p id=old>x</p></body></html>").await;
    call(&mut s, "Runtime.evaluate", json!({"expression": "document.open();document.write('<p id=new>fresh</p>');document.close();"})).await;
    let r = call(&mut s, "Runtime.evaluate", json!({"expression": "[!!document.getElementById('new'), !!document.getElementById('old')]", "returnByValue": true})).await;
    assert_eq!(r["result"]["value"], json!([true, false]));
}

#[tokio::test]
async fn a_debugger_statement_pauses_the_script_until_the_client_resumes_it() {
    let mut s = page_with("<html><body></body></html>").await;
    let (in_tx, in_rx) = mpsc::unbounded_channel();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel();
    let hub = Arc::new(Hub::new(in_rx, out_tx));
    s.engine.lock().await.set_pause_hub(Some(hub));
    call(&mut s, "Debugger.enable", json!({})).await;
    // what the client says while the script is stopped: inspect a variable, then resume
    in_tx
        .send(tokio_tungstenite::tungstenite::Message::Text(
            json!({"id": 7, "method": "Debugger.evaluateOnCallFrame", "params": {"callFrameId": "cf-1-0", "expression": "x * 10", "returnByValue": true}}).to_string().into(),
        ))
        .unwrap();
    in_tx
        .send(tokio_tungstenite::tungstenite::Message::Text(
            json!({"id": 8, "method": "Debugger.resume"})
                .to_string()
                .into(),
        ))
        .unwrap();
    let r = call(
        &mut s,
        "Runtime.evaluate",
        json!({"expression": "var x = 4; debugger; x + 1", "returnByValue": true}),
    )
    .await;
    assert_eq!(
        r["result"]["value"], 5,
        "the script ran to the end after the resume"
    );
    let mut seen = Vec::new();
    while let Ok(m) = out_rx.try_recv() {
        if let tokio_tungstenite::tungstenite::Message::Text(t) = m {
            seen.push(serde_json::from_str::<Value>(&t).unwrap());
        }
    }
    let paused = seen
        .iter()
        .find(|m| m["method"] == "Debugger.paused")
        .expect("a paused event");
    assert_eq!(paused["params"]["reason"], "debugCommand");
    let evaluated = seen
        .iter()
        .find(|m| m["id"] == 7)
        .expect("the evaluation was answered while paused");
    assert_eq!(evaluated["result"]["result"]["value"], 40);
    assert!(seen.iter().any(|m| m["method"] == "Debugger.resumed"));
}

#[tokio::test]
async fn registering_an_unreachable_service_worker_rejects_and_leaves_the_page_uncontrolled() {
    let mut s = page_with("<html><body></body></html>").await;
    // registering a worker whose script cannot be fetched rejects, and the page stays uncontrolled
    let r = call(&mut s, "Runtime.evaluate", json!({"expression": "navigator.serviceWorker.register('http://127.0.0.1:1/sw.js').then(function(){return 'ok'}, function(e){return 'rejected'})", "awaitPromise": true, "returnByValue": true})).await;
    assert_eq!(r["result"]["value"], "rejected");
    let ready = call(
        &mut s,
        "Runtime.evaluate",
        json!({"expression": "navigator.serviceWorker.controller === null", "returnByValue": true}),
    )
    .await;
    assert_eq!(ready["result"]["value"], true);
}

#[tokio::test]
async fn a_breakpoint_on_a_line_stops_the_script_there() {
    let mut s = page_with("<html><body></body></html>").await;
    let (in_tx, in_rx) = mpsc::unbounded_channel();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel();
    s.engine
        .lock()
        .await
        .set_pause_hub(Some(Arc::new(Hub::new(in_rx, out_tx))));
    call(&mut s, "Debugger.enable", json!({})).await;
    // the script is registered by its first evaluation; a breakpoint by URL applies to it from the start
    let bp = call(
        &mut s,
        "Debugger.setBreakpointByUrl",
        json!({"lineNumber": 2, "urlRegex": "probe\\.js$"}),
    )
    .await;
    assert!(bp["breakpointId"].is_string());
    for m in [
        json!({"id": 7, "method": "Debugger.evaluateOnCallFrame", "params": {"callFrameId": "cf-1-0", "expression": "b", "returnByValue": true}}),
        json!({"id": 8, "method": "Debugger.resume"}),
    ] {
        in_tx
            .send(tokio_tungstenite::tungstenite::Message::Text(
                m.to_string().into(),
            ))
            .unwrap();
    }
    let src = "var a = 1;\nvar b = 2;\nvar c = a + b;\nc\n//# sourceURL=probe.js";
    let r = call(
        &mut s,
        "Runtime.evaluate",
        json!({"expression": src, "returnByValue": true}),
    )
    .await;
    assert_eq!(r["result"]["value"], 3);
    let mut seen = Vec::new();
    while let Ok(m) = out_rx.try_recv() {
        if let tokio_tungstenite::tungstenite::Message::Text(t) = m {
            seen.push(serde_json::from_str::<Value>(&t).unwrap());
        }
    }
    let paused = seen
        .iter()
        .find(|m| m["method"] == "Debugger.paused")
        .expect("paused at the breakpoint");
    assert_eq!(
        paused["params"]["callFrames"][0]["location"]["lineNumber"],
        2
    );
    assert_eq!(paused["params"]["hitBreakpoints"][0], bp["breakpointId"]);
    // the statement before the breakpoint ran, the one on it had not
    let b = seen
        .iter()
        .find(|m| m["id"] == 7)
        .expect("answered while paused");
    assert_eq!(b["result"]["result"]["value"], 2);
}
