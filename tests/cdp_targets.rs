//! Item 7: browser contexts, targets, sessions, windows, permissions and Browser.close.

mod common;
use common::*;
use serde_json::{json, Value};

fn page(title: &str, body: &str) -> String {
    format!("<!doctype html><html><head><title>{title}</title></head><body>{body}</body></html>")
}

async fn setup() -> (Cdp, Fixture) {
    let fx = fixture(vec![
        ("/a", "text/html", page("Page A", "<p id=w>a</p>")),
        ("/b", "text/html", page("Page B", "<p id=w>b</p>")),
        (
            "/geo",
            "text/html",
            page(
                "geo",
                "<script>navigator.geolocation.getCurrentPosition(function(p){ console.log('lat ' + p.coords.latitude) }, function(e){ console.log('err ' + e.code) })</script>",
            ),
        ),
    ]);
    let addr = start_server().await;
    let mut c = Cdp::connect(addr).await;
    c.call(
        "Target.setAutoAttach",
        json!({"autoAttach": true, "flatten": true, "waitForDebuggerOnStart": false}),
    )
    .await
    .unwrap();
    (c, fx)
}

async fn eval_on(c: &mut Cdp, sid: &str, expr: &str) -> Value {
    c.page_on(
        sid,
        "Runtime.evaluate",
        json!({"expression": expr, "returnByValue": true}),
    )
    .await
    .unwrap()["result"]["value"]
        .clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn contexts_are_real_and_isolate_cookies() {
    let (mut c, fx) = setup().await;
    let a = c
        .call("Target.createBrowserContext", json!({}))
        .await
        .unwrap()["browserContextId"]
        .as_str()
        .unwrap()
        .to_string();
    let b = c
        .call("Target.createBrowserContext", json!({}))
        .await
        .unwrap()["browserContextId"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(a, b);
    assert_ne!(a, "default");
    let listed = c
        .call("Target.getBrowserContexts", json!({}))
        .await
        .unwrap();
    let ids: Vec<&str> = listed["browserContextIds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(
        ids.contains(&a.as_str()) && ids.contains(&b.as_str()) && !ids.contains(&"default"),
        "{ids:?}"
    );

    let (ta, sa) = c.new_page(&fx.url("/a"), Some(&a)).await;
    let (tb, sb) = c.new_page(&fx.url("/b"), Some(&b)).await;
    let info = c
        .call("Target.getTargetInfo", json!({"targetId": ta}))
        .await
        .unwrap();
    assert_eq!(info["targetInfo"]["browserContextId"], a.as_str());
    assert_eq!(info["targetInfo"]["url"], fx.url("/a"));
    assert_eq!(info["targetInfo"]["title"], "Page A");

    c.call(
        "Network.setCookie",
        json!({"name": "k", "value": "in-a", "url": fx.url("/"), "browserContextId": a}),
    )
    .await
    .ok();
    c.page_on(
        &sa,
        "Network.setCookie",
        json!({"name": "k", "value": "in-a", "url": fx.url("/")}),
    )
    .await
    .unwrap();
    let in_a = c
        .page_on(&sa, "Network.getAllCookies", json!({}))
        .await
        .unwrap();
    let in_b = c
        .page_on(&sb, "Network.getAllCookies", json!({}))
        .await
        .unwrap();
    assert_eq!(in_a["cookies"].as_array().unwrap().len(), 1);
    assert!(
        in_b["cookies"].as_array().unwrap().is_empty(),
        "context B does not see A's cookie: {in_b}"
    );
    let via_storage = c
        .call("Storage.getCookies", json!({"browserContextId": b}))
        .await
        .unwrap();
    assert!(via_storage["cookies"].as_array().unwrap().is_empty());
    // a page of context A sends A's cookie, B's page does not
    c.page_on(&sa, "Page.navigate", json!({"url": fx.url("/a")}))
        .await
        .unwrap();
    c.page_on(&sb, "Page.navigate", json!({"url": fx.url("/b")}))
        .await
        .unwrap();
    let reqs = fx.requests.lock().unwrap().clone();
    let last_a = reqs.iter().rev().find(|r| r.starts_with("GET /a")).unwrap();
    let last_b = reqs.iter().rev().find(|r| r.starts_with("GET /b")).unwrap();
    assert!(last_a.contains("k=in-a"), "{last_a}");
    assert!(!last_b.contains("k=in-a"), "{last_b}");
    let _ = tb;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disposing_a_context_closes_exactly_its_pages() {
    let (mut c, fx) = setup().await;
    let ctx = c
        .call("Target.createBrowserContext", json!({}))
        .await
        .unwrap()["browserContextId"]
        .as_str()
        .unwrap()
        .to_string();
    let (keep, _) = c.new_page(&fx.url("/a"), None).await;
    let (t1, _) = c.new_page(&fx.url("/a"), Some(&ctx)).await;
    let (t2, _) = c.new_page(&fx.url("/b"), Some(&ctx)).await;
    c.clear_events();
    c.call(
        "Target.disposeBrowserContext",
        json!({"browserContextId": ctx}),
    )
    .await
    .unwrap();
    let destroyed: Vec<String> = c
        .events_named("Target.targetDestroyed")
        .iter()
        .map(|e| e["params"]["targetId"].as_str().unwrap().to_string())
        .collect();
    assert!(
        destroyed.contains(&t1) && destroyed.contains(&t2) && !destroyed.contains(&keep),
        "{destroyed:?}"
    );
    let targets = c.call("Target.getTargets", json!({})).await.unwrap();
    let left: Vec<&str> = targets["targetInfos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["targetId"].as_str().unwrap())
        .collect();
    // the browser's own initial page is listed too (as in Chrome); the context's pages are gone
    assert!(left.contains(&keep.as_str()), "{left:?}");
    assert!(
        !left.contains(&t1.as_str()) && !left.contains(&t2.as_str()),
        "{left:?}"
    );
    assert!(c
        .call("Target.getBrowserContexts", json!({}))
        .await
        .unwrap()["browserContextIds"]
        .as_array()
        .unwrap()
        .is_empty());
    // gone for good; the default context cannot be disposed; unknown ids are errors
    assert!(c
        .call(
            "Target.disposeBrowserContext",
            json!({"browserContextId": ctx})
        )
        .await
        .is_err());
    assert!(c
        .call(
            "Target.disposeBrowserContext",
            json!({"browserContextId": "default"})
        )
        .await
        .is_err());
    assert!(c
        .call(
            "Target.createTarget",
            json!({"url": "about:blank", "browserContextId": ctx})
        )
        .await
        .is_err());
    assert!(c
        .call(
            "Target.createBrowserContext",
            json!({"proxyServer": "http://p:1"})
        )
        .await
        .is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn commands_follow_their_own_session_not_the_last_created_page() {
    let (mut c, fx) = setup().await;
    let (_, s1) = c.new_page(&fx.url("/a"), None).await;
    let (_, s2) = c.new_page(&fx.url("/b"), None).await;
    assert_eq!(eval_on(&mut c, &s1, "document.title").await, "Page A");
    assert_eq!(eval_on(&mut c, &s2, "document.title").await, "Page B");
    assert_eq!(
        eval_on(&mut c, &s1, "document.getElementById('w').textContent").await,
        "a"
    );
    // each page keeps its own state: lifecycle events for s1 carry s1's session id
    c.clear_events();
    c.page_on(&s1, "Page.enable", json!({})).await.unwrap();
    c.page_on(&s1, "Page.navigate", json!({"url": fx.url("/b")}))
        .await
        .unwrap();
    assert!(
        c.events
            .iter()
            .filter(|e| e["method"] == "Page.loadEventFired")
            .all(|e| e["sessionId"] == s1.as_str()),
        "{:?}",
        c.event_names()
    );
    assert_eq!(eval_on(&mut c, &s2, "document.title").await, "Page B");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn discovery_announces_creation_url_changes_and_destruction() {
    let (mut c, fx) = setup().await;
    let (existing, _) = c.new_page(&fx.url("/a"), None).await;
    c.clear_events();
    c.call("Target.setDiscoverTargets", json!({"discover": true}))
        .await
        .unwrap();
    let created = c.events_named("Target.targetCreated");
    // every open page is replayed (the browser's initial page too), each with its accurate URL
    let replayed = created
        .iter()
        .find(|e| e["params"]["targetInfo"]["targetId"] == existing.as_str())
        .expect("discovery replays existing targets");
    assert_eq!(
        replayed["params"]["targetInfo"]["url"],
        fx.url("/a"),
        "accurate URL, not about:blank"
    );

    c.clear_events();
    let (t, s) = c.new_page("about:blank", None).await;
    assert_eq!(
        c.events_named("Target.targetCreated").last().unwrap()["params"]["targetInfo"]["targetId"],
        t.as_str()
    );
    c.clear_events();
    c.page_on(&s, "Page.navigate", json!({"url": fx.url("/b")}))
        .await
        .unwrap();
    let changed = c.events_named("Target.targetInfoChanged");
    assert!(!changed.is_empty(), "{:?}", c.event_names());
    let last = changed.last().unwrap()["params"]["targetInfo"].clone();
    assert_eq!(
        (
            last["url"].as_str().unwrap(),
            last["title"].as_str().unwrap()
        ),
        (fx.url("/b").as_str(), "Page B")
    );

    let all = c.call("Target.getTargets", json!({})).await.unwrap();
    let urls: Vec<&str> = all["targetInfos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["url"].as_str().unwrap())
        .filter(|u| *u != "about:blank") // the browser's initial page
        .collect();
    assert_eq!(urls, [fx.url("/a").as_str(), fx.url("/b").as_str()]);

    c.clear_events();
    c.call("Target.closeTarget", json!({"targetId": t}))
        .await
        .unwrap();
    let names = c.event_names();
    let det = names
        .iter()
        .position(|n| n == "Target.detachedFromTarget")
        .expect("detached");
    let dest = names
        .iter()
        .position(|n| n == "Target.targetDestroyed")
        .expect("destroyed");
    assert!(det < dest, "{names:?}");
    assert!(
        c.call("Target.closeTarget", json!({"targetId": t}))
            .await
            .is_err(),
        "closing twice"
    );
    assert!(c
        .call("Target.getTargetInfo", json!({"targetId": "999"}))
        .await
        .is_err());
    assert_eq!(
        c.call("Target.getTargetInfo", json!({})).await.unwrap()["targetInfo"]["type"],
        "browser"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attach_detach_and_activate_manage_sessions() {
    let (mut c, fx) = setup().await;
    // turn auto-attach off so the explicit calls are what we observe
    c.call(
        "Target.setAutoAttach",
        json!({"autoAttach": false, "flatten": true, "waitForDebuggerOnStart": false}),
    )
    .await
    .unwrap();
    let (t, s) = c.new_page(&fx.url("/a"), None).await;
    c.clear_events();
    let att = c
        .call(
            "Target.attachToTarget",
            json!({"targetId": t, "flatten": true}),
        )
        .await
        .unwrap();
    assert_eq!(att["sessionId"], s.as_str());
    assert_eq!(c.events_named("Target.attachedToTarget").len(), 1);
    // attaching twice does not announce twice
    c.call(
        "Target.attachToTarget",
        json!({"targetId": t, "flatten": true}),
    )
    .await
    .unwrap();
    assert_eq!(c.events_named("Target.attachedToTarget").len(), 1);
    assert_eq!(eval_on(&mut c, &s, "1+1").await, 2);
    c.call("Target.activateTarget", json!({"targetId": t}))
        .await
        .unwrap();
    assert!(c
        .call("Target.activateTarget", json!({"targetId": "4242"}))
        .await
        .is_err());
    assert!(c
        .call("Target.attachToTarget", json!({"targetId": "4242"}))
        .await
        .is_err());

    c.clear_events();
    c.call("Target.detachFromTarget", json!({"sessionId": s}))
        .await
        .unwrap();
    let d = c.events_named("Target.detachedFromTarget");
    assert_eq!(
        (
            d[0]["params"]["sessionId"].as_str().unwrap(),
            d[0]["params"]["targetId"].as_str().unwrap()
        ),
        (s.as_str(), t.as_str())
    );
    let e = c
        .page_on(&s, "Runtime.evaluate", json!({"expression": "1"}))
        .await
        .unwrap_err();
    assert_eq!(e["code"], -32001, "a detached session is gone: {e}");
    assert!(
        c.call("Target.detachFromTarget", json!({"sessionId": s}))
            .await
            .is_err(),
        "detaching twice"
    );
    // the page itself lives on and can be re-attached
    c.call(
        "Target.attachToTarget",
        json!({"targetId": t, "flatten": true}),
    )
    .await
    .unwrap();
    assert_eq!(eval_on(&mut c, &s, "document.title").await, "Page A");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn windows_report_and_resize_the_viewport() {
    let (mut c, fx) = setup().await;
    let (t, s) = c.new_page(&fx.url("/a"), None).await;
    let w = c
        .call("Browser.getWindowForTarget", json!({"targetId": t}))
        .await
        .unwrap();
    let wid = w["windowId"].as_u64().unwrap();
    assert_eq!(w["bounds"]["width"], 1920);
    assert_eq!(w["bounds"]["windowState"], "normal");
    c.call(
        "Browser.setWindowBounds",
        json!({"windowId": wid, "bounds": {"width": 700, "height": 500, "left": 10, "top": 20}}),
    )
    .await
    .unwrap();
    assert_eq!(eval_on(&mut c, &s, "window.innerWidth").await, 700);
    let got = c
        .call("Browser.getWindowBounds", json!({"windowId": wid}))
        .await
        .unwrap();
    assert_eq!(
        (
            got["bounds"]["left"].as_i64(),
            got["bounds"]["height"].as_i64()
        ),
        (Some(10), Some(500))
    );
    assert!(c
        .call(
            "Browser.setWindowBounds",
            json!({"windowId": wid, "bounds": {"width": 0, "height": 5}})
        )
        .await
        .is_err());
    assert!(c
        .call(
            "Browser.setWindowBounds",
            json!({"windowId": wid, "bounds": {"windowState": "sideways"}})
        )
        .await
        .is_err());
    assert!(c
        .call("Browser.getWindowBounds", json!({"windowId": 9999}))
        .await
        .is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn permissions_are_per_context_and_validated() {
    let (mut c, fx) = setup().await;
    let a = c
        .call("Target.createBrowserContext", json!({}))
        .await
        .unwrap()["browserContextId"]
        .as_str()
        .unwrap()
        .to_string();
    let b = c
        .call("Target.createBrowserContext", json!({}))
        .await
        .unwrap()["browserContextId"]
        .as_str()
        .unwrap()
        .to_string();
    let (_, sa) = c.new_page("about:blank", Some(&a)).await;
    let (_, sb) = c.new_page("about:blank", Some(&b)).await;
    for s in [&sa, &sb] {
        c.page_on(s, "Runtime.enable", json!({})).await.unwrap();
        c.page_on(
            s,
            "Emulation.setGeolocationOverride",
            json!({"latitude": 1.5, "longitude": 2.5}),
        )
        .await
        .unwrap();
    }
    let e = c
        .call(
            "Browser.grantPermissions",
            json!({"permissions": ["geolocation", "teleport"], "browserContextId": a}),
        )
        .await
        .unwrap_err();
    assert_eq!(e["code"], -32602);
    assert!(e["message"].as_str().unwrap().contains("teleport"));
    c.call(
        "Browser.grantPermissions",
        json!({"permissions": ["geolocation"], "browserContextId": a}),
    )
    .await
    .unwrap();
    c.clear_events();
    c.page_on(&sa, "Page.navigate", json!({"url": fx.url("/geo")}))
        .await
        .unwrap();
    let lines = |c: &Cdp, sid: &str| -> Vec<String> {
        c.events
            .iter()
            .filter(|e| e["method"] == "Runtime.consoleAPICalled" && e["sessionId"] == sid)
            .map(|e| {
                e["params"]["args"][0]["value"]
                    .as_str()
                    .unwrap()
                    .to_string()
            })
            .collect()
    };
    assert_eq!(lines(&c, &sa), ["lat 1.5"]);
    c.page_on(&sb, "Page.navigate", json!({"url": fx.url("/geo")}))
        .await
        .unwrap();
    assert_eq!(lines(&c, &sb), ["err 1"], "context B was never granted");
    assert!(c
        .call(
            "Browser.grantPermissions",
            json!({"permissions": ["geolocation"], "browserContextId": "nope"})
        )
        .await
        .is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn browser_close_ends_the_connection_after_closing_every_page() {
    let (mut c, fx) = setup().await;
    c.call("Target.setDiscoverTargets", json!({"discover": true}))
        .await
        .unwrap();
    let (t1, _) = c.new_page(&fx.url("/a"), None).await;
    let (t2, _) = c.new_page(&fx.url("/b"), None).await;
    c.clear_events();
    c.call("Browser.close", json!({})).await.unwrap();
    let destroyed: Vec<String> = c
        .events_named("Target.targetDestroyed")
        .iter()
        .map(|e| e["params"]["targetId"].as_str().unwrap().to_string())
        .collect();
    assert!(
        destroyed.contains(&t1) && destroyed.contains(&t2),
        "{destroyed:?}"
    );
    assert!(
        c.closed_within(3000).await,
        "the server closes the socket after Browser.close"
    );
}
