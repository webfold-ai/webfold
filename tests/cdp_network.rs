//! Item 5: Network, Fetch and Storage for document requests, over a real WebSocket and a
//! loopback HTTP fixture that records every request it receives.

mod common;
use common::*;
use serde_json::{json, Value};

fn html(body: &str) -> String {
    format!("<!doctype html><html><head><title>t</title></head><body>{body}</body></html>")
}

fn page_route(path: &'static str, body: &str) -> Route {
    Route {
        path,
        status: 200,
        content_type: "text/html",
        headers: vec![],
        body: html(body),
    }
}

async fn start(routes: Vec<Route>) -> (Cdp, Fixture) {
    let fx = fixture_with(routes);
    let addr = start_server().await;
    let mut c = Cdp::with_page(addr).await;
    c.page("Page.enable", json!({})).await.unwrap();
    c.page("Runtime.enable", json!({})).await.unwrap();
    (c, fx)
}

fn requests(fx: &Fixture) -> Vec<String> {
    fx.requests.lock().unwrap().clone()
}

fn header_lines(req: &str, name: &str) -> Vec<String> {
    req.lines()
        .filter(|l| {
            l.to_ascii_lowercase()
                .starts_with(&format!("{}:", name.to_ascii_lowercase()))
        })
        .map(|l| l.split_once(':').unwrap().1.trim().to_string())
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_navigation_is_reported_as_one_document_request_with_a_readable_body() {
    let body = html("<p id=x>hello network</p>");
    let (mut c, fx) = start(vec![Route {
        path: "/doc",
        status: 203,
        content_type: "text/html",
        headers: vec![("X-Probe", "yes".into())],
        body: body.clone(),
    }])
    .await;
    c.page("Network.enable", json!({})).await.unwrap();
    c.clear_events();
    let nav = c
        .page("Page.navigate", json!({"url": fx.url("/doc")}))
        .await
        .unwrap();
    let names = c.event_names();
    let pos = |n: &str| {
        names
            .iter()
            .position(|x| x == n)
            .unwrap_or_else(|| panic!("{n} in {names:?}"))
    };
    assert!(pos("Network.requestWillBeSent") < pos("Network.responseReceived"));
    assert!(pos("Network.responseReceived") < pos("Network.loadingFinished"));
    let sent = c.events_named("Network.requestWillBeSent")[0]["params"].clone();
    assert_eq!(sent["request"]["method"], "GET");
    assert_eq!(sent["request"]["url"], fx.url("/doc"));
    assert_eq!(sent["type"], "Document");
    assert_eq!(sent["loaderId"], nav["loaderId"]);
    assert!(sent["request"]["headers"]["User-Agent"]
        .as_str()
        .unwrap()
        .starts_with("webfold/"));
    let recv = c.events_named("Network.responseReceived")[0]["params"].clone();
    assert_eq!(recv["response"]["status"], 203);
    assert_eq!(recv["response"]["mimeType"], "text/html");
    assert_eq!(recv["response"]["headers"]["x-probe"], "yes");
    assert_eq!(recv["requestId"], sent["requestId"]);
    assert_eq!(nav["responseCode"], 203);
    let got = c
        .page(
            "Network.getResponseBody",
            json!({"requestId": sent["requestId"]}),
        )
        .await
        .unwrap();
    assert_eq!(
        got["body"],
        body.as_str(),
        "the body as received, not the re-serialised DOM"
    );
    assert_eq!(got["base64Encoded"], false);
    let err = c
        .page("Network.getResponseBody", json!({"requestId": "nope"}))
        .await
        .unwrap_err();
    assert!(err["message"].as_str().unwrap().contains("No resource"));
    // disabled: no events at all
    c.page("Network.disable", json!({})).await.unwrap();
    c.clear_events();
    c.page("Page.navigate", json!({"url": fx.url("/doc")}))
        .await
        .unwrap();
    assert!(
        c.event_names().iter().all(|n| !n.starts_with("Network.")),
        "{:?}",
        c.event_names()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_request_is_loading_failed_with_the_chrome_error_text() {
    let (mut c, _fx) = start(vec![]).await;
    c.page("Network.enable", json!({})).await.unwrap();
    c.clear_events();
    let r = c
        .page("Page.navigate", json!({"url": "http://127.0.0.1:1/"}))
        .await
        .unwrap();
    assert_eq!(r["errorText"], "net::ERR_CONNECTION_REFUSED");
    let f = c.events_named("Network.loadingFailed");
    assert_eq!(f.len(), 1, "{:?}", c.event_names());
    assert_eq!(f[0]["params"]["errorText"], "net::ERR_CONNECTION_REFUSED");
    assert!(c.events_named("Network.responseReceived").is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn extra_headers_and_user_agent_are_sent_on_the_wire() {
    let (mut c, fx) = start(vec![page_route("/h", "<p>h</p>")]).await;
    c.page(
        "Network.setExtraHTTPHeaders",
        json!({"headers": {"X-Wf-Test": "alpha", "X-Other": "beta"}}),
    )
    .await
    .unwrap();
    c.page("Page.navigate", json!({"url": fx.url("/h")}))
        .await
        .unwrap();
    let first = requests(&fx).pop().unwrap();
    assert_eq!(header_lines(&first, "x-wf-test"), ["alpha"], "{first}");
    assert_eq!(header_lines(&first, "x-other"), ["beta"]);
    // user agent: one User-Agent header, the override, and navigator.userAgent agrees
    c.page(
        "Network.setUserAgentOverride",
        json!({"userAgent": "WfBot/9.9", "acceptLanguage": "de-DE"}),
    )
    .await
    .unwrap();
    c.page("Page.navigate", json!({"url": fx.url("/h")}))
        .await
        .unwrap();
    let second = requests(&fx).pop().unwrap();
    assert_eq!(
        header_lines(&second, "user-agent"),
        ["WfBot/9.9"],
        "{second}"
    );
    assert_eq!(header_lines(&second, "accept-language"), ["de-DE"]);
    assert_eq!(
        header_lines(&second, "x-wf-test"),
        ["alpha"],
        "extra headers persist"
    );
    assert_eq!(c.eval_value("navigator.userAgent").await, "WfBot/9.9");
    // clearing restores the default identity
    c.page("Network.setExtraHTTPHeaders", json!({"headers": {}}))
        .await
        .unwrap();
    c.page("Network.setUserAgentOverride", json!({"userAgent": ""}))
        .await
        .unwrap();
    c.page("Page.navigate", json!({"url": fx.url("/h")}))
        .await
        .unwrap();
    let third = requests(&fx).pop().unwrap();
    assert!(header_lines(&third, "x-wf-test").is_empty(), "{third}");
    assert!(
        header_lines(&third, "user-agent")[0].starts_with("webfold/")
            || header_lines(&third, "user-agent")[0].starts_with("Mozilla/5.0"),
        "the default identity is webfold's own or the stealth profile's Chrome agent, never the transport's: {:?}",
        header_lines(&third, "user-agent")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_cookie_jar_stores_matches_sends_and_deletes() {
    // The pinned transport keeps one value per response header name, so each Set-Cookie
    // arrives on its own response here.
    let (mut c, fx) = start(vec![
        Route {
            path: "/login",
            status: 200,
            content_type: "text/html",
            headers: vec![("Set-Cookie", "sid=abc123; Path=/; HttpOnly".into())],
            body: html("<script>document.cookie = \"js=7\"</script><p>in</p>"),
        },
        Route {
            path: "/theme",
            status: 200,
            content_type: "text/html",
            headers: vec![("Set-Cookie", "theme=dark; Path=/; Max-Age=3600".into())],
            body: html("<p>t</p>"),
        },
        Route {
            path: "/scope",
            status: 200,
            content_type: "text/html",
            headers: vec![("Set-Cookie", "scoped=1; Path=/admin".into())],
            body: html("<p>s</p>"),
        },
        page_route("/other", "<p>other</p>"),
        page_route("/admin/panel", "<p>admin</p>"),
    ])
    .await;
    c.page("Page.navigate", json!({"url": fx.url("/scope")}))
        .await
        .unwrap();
    c.page("Page.navigate", json!({"url": fx.url("/theme")}))
        .await
        .unwrap();
    c.page("Page.navigate", json!({"url": fx.url("/login")}))
        .await
        .unwrap();
    let names = |v: &serde_json::Value| -> Vec<String> {
        let mut n: Vec<String> = v["cookies"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_string())
            .collect();
        n.sort();
        n
    };
    let all = c.page("Network.getCookies", json!({})).await.unwrap();
    // applicable to the page URL (/login): scoped=/admin is not; js was written by page script
    assert_eq!(names(&all), ["js", "sid", "theme"], "{all}");
    let sid = all["cookies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["name"] == "sid")
        .unwrap()
        .clone();
    assert_eq!(sid["httpOnly"], true);
    assert_eq!(sid["domain"], "127.0.0.1");
    assert_eq!(sid["session"], true);
    let theme = all["cookies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["name"] == "theme")
        .unwrap()
        .clone();
    assert_eq!(theme["session"], false);
    assert!(theme["expires"].as_f64().unwrap() > 1.0e9);
    // HttpOnly is invisible to script
    let doc_cookie = c.eval_value("document.cookie").await;
    assert!(
        doc_cookie.as_str().unwrap().contains("theme=dark")
            && !doc_cookie.as_str().unwrap().contains("sid="),
        "{doc_cookie}"
    );
    // getAllCookies sees the path-scoped one too
    let everything = c.page("Network.getAllCookies", json!({})).await.unwrap();
    assert_eq!(names(&everything), ["js", "scoped", "sid", "theme"]);

    // the next request carries them (path-scoped only where it matches)
    c.page("Page.navigate", json!({"url": fx.url("/other")}))
        .await
        .unwrap();
    let sent = header_lines(&requests(&fx).pop().unwrap(), "cookie").join(";");
    for want in ["sid=abc123", "theme=dark", "js=7"] {
        assert!(sent.contains(want), "{want} in {sent}");
    }
    assert!(!sent.contains("scoped"), "{sent}");
    c.page("Page.navigate", json!({"url": fx.url("/admin/panel")}))
        .await
        .unwrap();
    assert!(header_lines(&requests(&fx).pop().unwrap(), "cookie")
        .join(";")
        .contains("scoped=1"));

    // setCookie / setCookies / delete / clear
    c.page(
        "Network.setCookie",
        json!({"name": "manual", "value": "m", "url": fx.url("/")}),
    )
    .await
    .unwrap();
    c.page(
        "Network.setCookies",
        json!({"cookies": [{"name": "b1", "value": "1", "domain": "127.0.0.1", "path": "/"}]}),
    )
    .await
    .unwrap();
    c.page("Page.navigate", json!({"url": fx.url("/other")}))
        .await
        .unwrap();
    let sent = header_lines(&requests(&fx).pop().unwrap(), "cookie").join(";");
    assert!(sent.contains("manual=m") && sent.contains("b1=1"), "{sent}");
    c.page(
        "Network.deleteCookies",
        json!({"name": "manual", "url": fx.url("/")}),
    )
    .await
    .unwrap();
    let after = c.page("Network.getAllCookies", json!({})).await.unwrap();
    assert!(!names(&after).contains(&"manual".to_string()));
    assert!(
        c.page("Network.setCookie", json!({"name": "x", "value": "y"}))
            .await
            .is_err(),
        "needs url or domain"
    );
    // Storage.* act on the whole context
    let st = c
        .call("Storage.getCookies", json!({"browserContextId": "default"}))
        .await
        .unwrap();
    assert!(names(&st).contains(&"sid".to_string()));
    c.call(
        "Storage.clearCookies",
        json!({"browserContextId": "default"}),
    )
    .await
    .unwrap();
    assert!(
        c.page("Network.getAllCookies", json!({})).await.unwrap()["cookies"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    c.call(
        "Storage.setCookies",
        json!({"cookies": [{"name": "s", "value": "1", "domain": "127.0.0.1"}]}),
    )
    .await
    .unwrap();
    assert_eq!(
        names(&c.page("Network.getAllCookies", json!({})).await.unwrap()),
        ["s"]
    );
    c.page("Network.clearBrowserCookies", json!({}))
        .await
        .unwrap();
    assert!(
        c.page("Network.getAllCookies", json!({})).await.unwrap()["cookies"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn offline_mode_and_blocked_urls_fail_requests_without_touching_the_server() {
    let (mut c, fx) = start(vec![
        page_route("/a", "<p>a</p>"),
        page_route("/ads/x", "<p>ad</p>"),
    ])
    .await;
    c.page("Network.enable", json!({})).await.unwrap();
    c.page("Network.setBlockedURLs", json!({"urls": ["*/ads/*"]}))
        .await
        .unwrap();
    let r = c
        .page("Page.navigate", json!({"url": fx.url("/ads/x")}))
        .await
        .unwrap();
    assert_eq!(r["errorText"], "net::ERR_BLOCKED_BY_CLIENT");
    assert!(requests(&fx).is_empty());
    c.page("Page.navigate", json!({"url": fx.url("/a")}))
        .await
        .unwrap();
    assert_eq!(requests(&fx).len(), 1, "unblocked URLs still load");
    c.page(
        "Network.emulateNetworkConditions",
        json!({"offline": true, "latency": 0, "downloadThroughput": -1, "uploadThroughput": -1}),
    )
    .await
    .unwrap();
    let r = c
        .page("Page.navigate", json!({"url": fx.url("/a")}))
        .await
        .unwrap();
    assert_eq!(r["errorText"], "net::ERR_INTERNET_DISCONNECTED");
    assert_eq!(requests(&fx).len(), 1);
    c.page(
        "Network.emulateNetworkConditions",
        json!({"offline": false, "latency": 0, "downloadThroughput": -1, "uploadThroughput": -1}),
    )
    .await
    .unwrap();
    assert!(c
        .page("Page.navigate", json!({"url": fx.url("/a")}))
        .await
        .unwrap()["errorText"]
        .is_null());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fetch_fulfill_serves_the_clients_response_and_never_reaches_the_server() {
    let (mut c, fx) = start(vec![page_route("/real", "<p>real</p>")]).await;
    c.page("Network.enable", json!({})).await.unwrap();
    c.page(
        "Fetch.enable",
        json!({"patterns": [{"urlPattern": "*/mock/*"}]}),
    )
    .await
    .unwrap();
    c.clear_events();
    let nav = c
        .start("Page.navigate", json!({"url": fx.url("/mock/page")}))
        .await;
    let paused = c.wait_event("Fetch.requestPaused").await;
    assert_eq!(paused["request"]["url"], fx.url("/mock/page"));
    assert_eq!(paused["resourceType"], "Document");
    assert_eq!(paused["frameId"], c.frame());
    let net_id = c.events_named("Network.requestWillBeSent")[0]["params"]["requestId"].clone();
    assert_eq!(
        paused["networkId"], net_id,
        "Fetch and Network ids correlate"
    );
    assert!(
        c.no_response_yet(nav, 300).await,
        "Page.navigate stays pending while paused"
    );
    use std::io::Write as _;
    let body = {
        let mut b = Vec::new();
        write!(b, "{}", html("<p id=\"m\">from the client</p>")).unwrap();
        b
    };
    let b64 = {
        // standard base64 without extra crates
        const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for ch in body.chunks(3) {
            let n = (u32::from(ch[0]) << 16)
                | (u32::from(*ch.get(1).unwrap_or(&0)) << 8)
                | u32::from(*ch.get(2).unwrap_or(&0));
            for i in 0..4 {
                if i <= ch.len() {
                    out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    };
    c.page(
        "Fetch.fulfillRequest",
        json!({"requestId": paused["requestId"], "responseCode": 201,
               "responseHeaders": [{"name": "Content-Type", "value": "text/html"}, {"name": "X-Mock", "value": "1"}],
               "body": b64}),
    )
    .await
    .unwrap();
    let r = c.finish(nav).await.unwrap();
    assert_eq!(r["responseCode"], 201);
    assert!(r["errorText"].is_null());
    assert_eq!(
        c.eval_value("document.getElementById('m').textContent")
            .await,
        "from the client"
    );
    assert!(
        requests(&fx).is_empty(),
        "a fulfilled request never touches the network"
    );
    let recv = c.events_named("Network.responseReceived")[0]["params"].clone();
    assert_eq!(recv["response"]["status"], 201);
    assert_eq!(recv["response"]["headers"]["X-Mock"], "1");
    // an unmatched URL is not paused
    c.clear_events();
    c.page("Page.navigate", json!({"url": fx.url("/real")}))
        .await
        .unwrap();
    assert!(c.events_named("Fetch.requestPaused").is_empty());
    assert_eq!(requests(&fx).len(), 1);
    // resolving an unknown or already-resolved request is an error
    let e = c
        .page(
            "Fetch.fulfillRequest",
            json!({"requestId": paused["requestId"], "responseCode": 200}),
        )
        .await
        .unwrap_err();
    assert_eq!(e["code"], -32602);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fetch_continue_can_rewrite_the_request_and_fail_aborts_it() {
    let (mut c, fx) = start(vec![
        page_route("/orig", "<p id=w>orig</p>"),
        page_route("/redirected", "<p id=w>redirected</p>"),
    ])
    .await;
    c.page("Network.enable", json!({})).await.unwrap();
    c.page("Fetch.enable", json!({"patterns": [{"urlPattern": "*"}]}))
        .await
        .unwrap();
    // continue unchanged
    let nav = c
        .start("Page.navigate", json!({"url": fx.url("/orig")}))
        .await;
    let p = c.wait_event("Fetch.requestPaused").await;
    c.clear_events();
    c.page(
        "Fetch.continueRequest",
        json!({"requestId": p["requestId"]}),
    )
    .await
    .unwrap();
    assert!(c.finish(nav).await.unwrap()["errorText"].is_null());
    assert_eq!(
        c.eval_value("document.getElementById('w').textContent")
            .await,
        "orig"
    );
    // continue with a different URL and an extra header
    c.clear_events();
    let nav = c
        .start("Page.navigate", json!({"url": fx.url("/orig")}))
        .await;
    let p = c.wait_event("Fetch.requestPaused").await;
    c.page(
        "Fetch.continueRequest",
        json!({"requestId": p["requestId"], "url": fx.url("/redirected"),
               "headers": [{"name": "X-Rewritten", "value": "yes"}]}),
    )
    .await
    .unwrap();
    c.finish(nav).await.unwrap();
    assert_eq!(
        c.eval_value("document.getElementById('w').textContent")
            .await,
        "redirected"
    );
    let last = requests(&fx).pop().unwrap();
    assert!(last.starts_with("GET /redirected"), "{last}");
    assert_eq!(header_lines(&last, "x-rewritten"), ["yes"]);
    // fail
    c.clear_events();
    let before = requests(&fx).len();
    let nav = c
        .start("Page.navigate", json!({"url": fx.url("/orig")}))
        .await;
    let p = c.wait_event("Fetch.requestPaused").await;
    c.page(
        "Fetch.failRequest",
        json!({"requestId": p["requestId"], "errorReason": "ConnectionRefused"}),
    )
    .await
    .unwrap();
    let r = c.finish(nav).await.unwrap();
    assert_eq!(r["errorText"], "net::ERR_CONNECTION_REFUSED");
    assert_eq!(
        requests(&fx).len(),
        before,
        "a failed request never reaches the server"
    );
    assert_eq!(
        c.events_named("Network.loadingFailed")[0]["params"]["errorText"],
        "net::ERR_CONNECTION_REFUSED"
    );
    // disable: requests flow again
    c.page("Fetch.disable", json!({})).await.unwrap();
    c.clear_events();
    c.page("Page.navigate", json!({"url": fx.url("/orig")}))
        .await
        .unwrap();
    assert!(c.events_named("Fetch.requestPaused").is_empty());
    // only Document patterns match document requests
    c.page(
        "Fetch.enable",
        json!({"patterns": [{"urlPattern": "*", "resourceType": "Image"}]}),
    )
    .await
    .unwrap();
    c.clear_events();
    c.page("Page.navigate", json!({"url": fx.url("/orig")}))
        .await
        .unwrap();
    assert!(c.events_named("Fetch.requestPaused").is_empty());
}

// ───────────────────────── external style sheets ─────────────────────────

fn link_page(href: &str) -> String {
    html(&format!(
        "<link rel=\"stylesheet\" href=\"{href}\"><p>x</p>"
    ))
}

fn sheets() -> Value {
    json!({"expression": "document.styleSheets.length", "returnByValue": true})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_style_sheet_that_never_answers_is_a_failed_load_not_a_hang() {
    let stall = never_answering_server();
    let (mut c, fx) = start(vec![Route {
        path: "/doc",
        status: 200,
        content_type: "text/html",
        headers: vec![],
        body: link_page(&format!("{stall}/x.css")),
    }])
    .await;
    let started = std::time::Instant::now();
    c.page("Page.navigate", json!({"url": fx.url("/doc")}))
        .await
        .unwrap();
    let took = started.elapsed();
    assert!(
        took < std::time::Duration::from_secs(30),
        "navigation waited {took:?}"
    );
    let r = c.page("Runtime.evaluate", sheets()).await.unwrap();
    assert_eq!(r["result"]["value"], json!(0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_style_sheet_body_that_stalls_after_headers_is_a_failed_load() {
    let stall = stalling_server(
        "HTTP/1.1 200 OK\r\nContent-Type: text/css\r\nContent-Length: 999999\r\n\r\n",
    );
    let (mut c, fx) = start(vec![Route {
        path: "/doc",
        status: 200,
        content_type: "text/html",
        headers: vec![],
        body: link_page(&format!("{stall}/x.css")),
    }])
    .await;
    let started = std::time::Instant::now();
    c.page("Page.navigate", json!({"url": fx.url("/doc")}))
        .await
        .unwrap();
    let took = started.elapsed();
    assert!(
        took < std::time::Duration::from_secs(30),
        "navigation waited {took:?}"
    );
    let r = c.page("Runtime.evaluate", sheets()).await.unwrap();
    assert_eq!(r["result"]["value"], json!(0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_style_sheet_redirect_chain_to_a_black_hole_is_bounded() {
    let stall = never_answering_server();
    let (mut c, fx) = start(vec![
        Route {
            path: "/doc",
            status: 200,
            content_type: "text/html",
            headers: vec![],
            body: link_page("/r1"),
        },
        Route {
            path: "/r1",
            status: 302,
            content_type: "text/plain",
            headers: vec![("Location", "/r2".to_string())],
            body: String::new(),
        },
        Route {
            path: "/r2",
            status: 302,
            content_type: "text/plain",
            headers: vec![("Location", format!("{stall}/x.css"))],
            body: String::new(),
        },
    ])
    .await;
    let started = std::time::Instant::now();
    c.page("Page.navigate", json!({"url": fx.url("/doc")}))
        .await
        .unwrap();
    let took = started.elapsed();
    assert!(
        took < std::time::Duration::from_secs(30),
        "navigation waited {took:?}"
    );
    let got = requests(&fx);
    assert!(
        got.iter().any(|q| q.starts_with("GET /r1 ")),
        "r1 not requested"
    );
    assert!(
        got.iter().any(|q| q.starts_with("GET /r2 ")),
        "r2 not requested"
    );
    let r = c.page("Runtime.evaluate", sheets()).await.unwrap();
    assert_eq!(r["result"]["value"], json!(0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_style_sheet_redirect_is_checked_on_every_hop() {
    let forbidden = fixture_with(vec![Route {
        path: "/evil.css",
        status: 200,
        content_type: "text/css",
        headers: vec![],
        body: ".x{color:red}".to_string(),
    }]);
    let (mut c, fx) = start(vec![
        Route {
            path: "/doc",
            status: 200,
            content_type: "text/html",
            headers: vec![("Content-Security-Policy", "style-src 'self'".to_string())],
            body: link_page("/redir.css"),
        },
        Route {
            path: "/redir.css",
            status: 302,
            content_type: "text/plain",
            headers: vec![("Location", forbidden.url("/evil.css"))],
            body: String::new(),
        },
        Route {
            path: "/ok.css",
            status: 200,
            content_type: "text/css",
            headers: vec![],
            body: ".x{color:green}".to_string(),
        },
    ])
    .await;
    c.page("Page.navigate", json!({"url": fx.url("/doc")}))
        .await
        .unwrap();
    // The first hop (`/redir.css`) is same-origin and allowed; the redirect target is not.
    assert!(
        forbidden.requests.lock().unwrap().is_empty(),
        "the CSP-forbidden redirect target was fetched"
    );
    let r = c.page("Runtime.evaluate", sheets()).await.unwrap();
    assert_eq!(r["result"]["value"], json!(0));
    // Positive control: a same-origin sheet on the same page is fetched and applied.
    let insert = "(()=>{const l=document.createElement('link');l.setAttribute('rel','stylesheet');l.setAttribute('href','/ok.css');document.head.appendChild(l);return document.styleSheets.length})()";
    let r = c
        .page(
            "Runtime.evaluate",
            json!({"expression": insert, "returnByValue": true}),
        )
        .await
        .unwrap();
    assert_eq!(r["result"]["value"], json!(1));
    assert!(requests(&fx).iter().any(|q| q.starts_with("GET /ok.css ")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_link_inside_a_template_is_not_fetched() {
    let (mut c, fx) = start(vec![
        Route {
            path: "/doc",
            status: 200,
            content_type: "text/html",
            headers: vec![],
            body: html("<template><link rel=\"stylesheet\" href=\"/t.css\"></template><p>x</p>"),
        },
        Route {
            path: "/t.css",
            status: 200,
            content_type: "text/css",
            headers: vec![],
            body: ".x{color:red}".to_string(),
        },
    ])
    .await;
    c.page("Page.navigate", json!({"url": fx.url("/doc")}))
        .await
        .unwrap();
    assert!(
        !requests(&fx).iter().any(|q| q.starts_with("GET /t.css ")),
        "a link in an inert <template> was fetched"
    );
}
