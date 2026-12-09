//! Shared harness for the `cdp_*` integration tests: an in-process webfold CDP server, a small
//! WebSocket CDP client that records every event, and a loopback HTTP fixture server.
#![allow(dead_code)]

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener as StdListener};
use std::sync::{Arc, Mutex};
use tokio_tungstenite::tungstenite::Message;

pub type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Start the CDP server on an ephemeral loopback port.
pub async fn start_server() -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(webfold::cdp::serve_listener(
        webfold::engine::Engine::new(),
        listener,
    ));
    addr
}

/// Start the CDP server on an ephemeral loopback port with a configured engine.
pub async fn start_server_with(engine: webfold::engine::Engine) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(webfold::cdp::serve_listener(engine, listener));
    addr
}

pub struct Cdp {
    ws: Ws,
    next_id: u64,
    /// Every event received so far, in arrival order (sessionId preserved).
    pub events: Vec<Value>,
    pub session: Option<String>,
}

impl Cdp {
    pub async fn connect(addr: SocketAddr) -> Self {
        let (ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/"))
            .await
            .expect("ws connect");
        Self {
            ws,
            next_id: 1,
            events: Vec::new(),
            session: None,
        }
    }

    /// Connect, create a blank page and attach to it (flatten mode).
    pub async fn with_page(addr: SocketAddr) -> Self {
        let mut c = Self::connect(addr).await;
        c.call(
            "Target.setAutoAttach",
            json!({"autoAttach": true, "flatten": true, "waitForDebuggerOnStart": false}),
        )
        .await
        .expect("autoattach");
        let t = c
            .call("Target.createTarget", json!({"url": "about:blank"}))
            .await
            .expect("createTarget");
        c.session = Some(format!("WFS-{}", t["targetId"].as_str().expect("targetId")));
        c
    }

    /// The attached page's main frame id: as in Chrome, the id of its target.
    pub fn frame(&self) -> String {
        self.session
            .as_deref()
            .and_then(|s| s.strip_prefix("WFS-"))
            .expect("no page session")
            .to_string()
    }

    /// Browser-scoped call (no sessionId).
    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value, Value> {
        self.send(None, method, params).await
    }

    /// Page-scoped call on the attached session.
    pub async fn page(&mut self, method: &str, params: Value) -> Result<Value, Value> {
        let s = self.session.clone().expect("no page session");
        self.send(Some(&s), method, params).await
    }

    pub async fn page_on(
        &mut self,
        session: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, Value> {
        self.send(Some(session), method, params).await
    }

    async fn send(
        &mut self,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value, Value> {
        let id = self.next_id;
        self.next_id += 1;
        let mut msg = json!({"id": id, "method": method, "params": params});
        if let Some(s) = session {
            msg["sessionId"] = json!(s);
        }
        self.ws
            .send(Message::Text(msg.to_string()))
            .await
            .expect("send");
        loop {
            let frame = tokio::time::timeout(std::time::Duration::from_secs(20), self.ws.next())
                .await
                .unwrap_or_else(|_| panic!("timeout waiting for response to {method}"))
                .expect("stream open")
                .expect("frame");
            let Message::Text(t) = frame else { continue };
            let v: Value = serde_json::from_str(&t).expect("json");
            if v["id"] == id {
                return match v.get("error") {
                    Some(e) => Err(e.clone()),
                    None => Ok(v["result"].clone()),
                };
            }
            self.events.push(v);
        }
    }

    /// Read frames for up to `ms` so late (timer-driven) events are captured.
    pub async fn settle(&mut self, ms: u64) {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(ms);
        while let Ok(Some(Ok(Message::Text(t)))) =
            tokio::time::timeout_at(deadline, self.ws.next()).await
        {
            if let Ok(v) = serde_json::from_str::<Value>(&t) {
                self.events.push(v);
            }
        }
    }

    pub fn clear_events(&mut self) {
        self.events.clear();
    }

    /// Events named `method`, in order.
    pub fn events_named(&self, method: &str) -> Vec<&Value> {
        self.events
            .iter()
            .filter(|e| e["method"] == method)
            .collect()
    }

    /// Event method names in arrival order.
    pub fn event_names(&self) -> Vec<String> {
        self.events
            .iter()
            .map(|e| {
                let m = e["method"].as_str().unwrap_or("?");
                if m == "Page.lifecycleEvent" {
                    format!("lifecycle:{}", e["params"]["name"].as_str().unwrap_or("?"))
                } else {
                    m.to_string()
                }
            })
            .collect()
    }

    /// `Runtime.evaluate` by value on the page, returning the CDP result object.
    pub async fn eval(&mut self, expression: &str) -> Value {
        self.page(
            "Runtime.evaluate",
            json!({"expression": expression, "returnByValue": true}),
        )
        .await
        .expect("evaluate")
    }

    pub async fn eval_value(&mut self, expression: &str) -> Value {
        self.eval(expression).await["result"]["value"].clone()
    }
}

/// A loopback HTTP fixture: serves `routes` (path -> (content type, body)) and records every
/// request's raw head so tests can assert on headers.
pub struct Fixture {
    pub base: String,
    pub requests: Arc<Mutex<Vec<String>>>,
}

pub fn fixture(routes: Vec<(&'static str, &'static str, String)>) -> Fixture {
    fixture_with(
        routes
            .into_iter()
            .map(|(p, c, b)| Route {
                path: p,
                status: 200,
                content_type: c,
                headers: Vec::new(),
                body: b,
            })
            .collect(),
    )
}

/// A fixture route with a chosen status and extra response headers (e.g. `Set-Cookie`).
#[derive(Clone)]
pub struct Route {
    pub path: &'static str,
    pub status: u16,
    pub content_type: &'static str,
    pub headers: Vec<(&'static str, String)>,
    pub body: String,
}

pub fn fixture_with(routes: Vec<Route>) -> Fixture {
    let listener = StdListener::bind("127.0.0.1:0").expect("fixture bind");
    let port = listener.local_addr().expect("addr").port();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = requests.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let routes = routes.clone();
            let log = log.clone();
            std::thread::spawn(move || {
                // read the head, then as much of the body as Content-Length announces
                let mut data: Vec<u8> = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    let n = stream.read(&mut chunk).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    data.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&data).to_string();
                    if let Some(end) = text.find("\r\n\r\n") {
                        let want = text[..end]
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                k.eq_ignore_ascii_case("content-length")
                                    .then(|| v.trim().parse::<usize>().ok())
                                    .flatten()
                            })
                            .unwrap_or(0);
                        if data.len() >= end + 4 + want {
                            break;
                        }
                    }
                }
                let head = String::from_utf8_lossy(&data).to_string();
                let path = head
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/")
                    .split('?')
                    .next()
                    .unwrap_or("/")
                    .to_string();
                log.lock().expect("log").push(head);
                let route = routes
                    .iter()
                    .find(|r| r.path == path)
                    .cloned()
                    .unwrap_or(Route {
                        path: "",
                        status: 404,
                        content_type: "text/plain",
                        headers: Vec::new(),
                        body: "not found".to_string(),
                    });
                let extra: String = route
                    .headers
                    .iter()
                    .map(|(k, v)| format!("{k}: {v}\r\n"))
                    .collect();
                let resp = format!(
                    "HTTP/1.1 {} X\r\nContent-Type: {}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                    route.status,
                    route.content_type,
                    route.body.len(),
                    route.body
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(100)));
                let mut tail = [0u8; 256];
                while let Ok(n) = stream.read(&mut tail) {
                    if n == 0 {
                        break;
                    }
                }
            });
        }
    });
    Fixture {
        base: format!("http://127.0.0.1:{port}"),
        requests,
    }
}

impl Fixture {
    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }
}

/// A loopback server that accepts a connection, reads the request, and never answers.
/// Its threads stay parked for the rest of the test process.
pub fn never_answering_server() -> String {
    stalling_server("")
}

/// A loopback server that writes `head` (full HTTP headers, ending in a blank line) and then
/// stops: the announced body never arrives. With an empty `head` it never answers at all.
pub fn stalling_server(head: &'static str) -> String {
    let listener = StdListener::bind("127.0.0.1:0").expect("stall bind");
    let port = listener.local_addr().expect("addr").port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                if !head.is_empty() {
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.flush();
                }
                std::thread::sleep(std::time::Duration::from_secs(3600));
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}

impl Cdp {
    /// DOM node id of the first match of `selector` (0 when there is none).
    pub async fn node(&mut self, selector: &str) -> u64 {
        let doc = self
            .page("DOM.getDocument", serde_json::json!({"depth": 0}))
            .await
            .expect("doc");
        let root = doc["root"]["nodeId"].as_u64().expect("root");
        self.page(
            "DOM.querySelector",
            serde_json::json!({"nodeId": root, "selector": selector}),
        )
        .await
        .expect("querySelector")["nodeId"]
            .as_u64()
            .expect("nodeId")
    }

    /// Viewport coordinates of the centre of the element's first content quad.
    pub async fn center(&mut self, selector: &str) -> (f64, f64) {
        let n = self.node(selector).await;
        assert!(n > 0, "no element for {selector}");
        let q = self
            .page("DOM.getContentQuads", serde_json::json!({"nodeId": n}))
            .await
            .unwrap_or_else(|e| panic!("quads for {selector}: {e}"));
        let q: Vec<f64> = q["quads"][0]
            .as_array()
            .expect("quad")
            .iter()
            .map(|v| v.as_f64().expect("num"))
            .collect();
        ((q[0] + q[2]) / 2.0, (q[1] + q[5]) / 2.0)
    }

    pub async fn mouse(&mut self, kind: &str, x: f64, y: f64, button: &str, click_count: u32) {
        self.page(
            "Input.dispatchMouseEvent",
            serde_json::json!({"type": kind, "x": x, "y": y, "button": button, "clickCount": click_count, "buttons": 0}),
        )
        .await
        .expect("mouse event");
    }

    /// A full left click at the centre of `selector`.
    pub async fn click(&mut self, selector: &str) {
        let (x, y) = self.center(selector).await;
        self.mouse("mouseMoved", x, y, "none", 0).await;
        self.mouse("mousePressed", x, y, "left", 1).await;
        self.mouse("mouseReleased", x, y, "left", 1).await;
    }

    /// Press and release one key; `text` is what the key types (empty for non-printing keys).
    pub async fn key(&mut self, key: &str, text: &str, modifiers: u32) {
        let down = serde_json::json!({"type": if text.is_empty() { "rawKeyDown" } else { "keyDown" }, "key": key, "code": key, "text": text, "modifiers": modifiers});
        self.page("Input.dispatchKeyEvent", down)
            .await
            .expect("keyDown");
        self.page(
            "Input.dispatchKeyEvent",
            serde_json::json!({"type": "keyUp", "key": key, "code": key, "modifiers": modifiers}),
        )
        .await
        .expect("keyUp");
    }

    pub async fn type_text(&mut self, text: &str) {
        for ch in text.chars() {
            let s = ch.to_string();
            self.key(&s, &s, 0).await;
        }
    }

    /// Console lines announced so far, in order.
    pub fn console_lines(&self) -> Vec<String> {
        self.events_named("Runtime.consoleAPICalled")
            .iter()
            .map(|e| {
                e["params"]["args"][0]["value"]
                    .as_str()
                    .unwrap_or("")
                    .to_string()
            })
            .collect()
    }
}

impl Cdp {
    /// Send a page-scoped command without waiting for its response; pair with [`Cdp::finish`].
    pub async fn start(&mut self, method: &str, params: serde_json::Value) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let s = self.session.clone().expect("no page session");
        let msg = serde_json::json!({"id": id, "method": method, "params": params, "sessionId": s});
        self.ws
            .send(Message::Text(msg.to_string()))
            .await
            .expect("send");
        id
    }

    /// Read frames until the response to `id` arrives (events are recorded).
    pub async fn finish(&mut self, id: u64) -> Result<Value, Value> {
        if let Some(pos) = self.events.iter().position(|e| e["id"] == id) {
            let v = self.events.remove(pos);
            return match v.get("error") {
                Some(e) => Err(e.clone()),
                None => Ok(v["result"].clone()),
            };
        }
        loop {
            let frame = tokio::time::timeout(std::time::Duration::from_secs(20), self.ws.next())
                .await
                .expect("response within 20s")
                .expect("stream open")
                .expect("frame");
            let Message::Text(t) = frame else { continue };
            let v: Value = serde_json::from_str(&t).expect("json");
            if v["id"] == id {
                return match v.get("error") {
                    Some(e) => Err(e.clone()),
                    None => Ok(v["result"].clone()),
                };
            }
            self.events.push(v);
        }
    }

    /// Wait until an event named `method` has been received (searching what is already
    /// buffered first) and return its params.
    pub async fn wait_event(&mut self, method: &str) -> Value {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            if let Some(e) = self.events.iter().find(|e| e["method"] == method) {
                return e["params"].clone();
            }
            let frame = tokio::time::timeout_at(deadline, self.ws.next())
                .await
                .unwrap_or_else(|_| panic!("timeout waiting for event {method}"))
                .expect("stream open")
                .expect("frame");
            if let Message::Text(t) = frame {
                self.events.push(serde_json::from_str(&t).expect("json"));
            }
        }
    }

    /// True if a response with this `id` has not been seen (used to prove a command is held).
    pub async fn no_response_yet(&mut self, id: u64, ms: u64) -> bool {
        self.settle(ms).await;
        !self.events.iter().any(|e| e["id"] == id)
    }
}

/// Standard base64 decode (tests carry no base64 crate).
pub fn b64_decode(s: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let (mut buf, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        buf = (buf << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    out
}

/// `(width, height)` from a PNG's IHDR.
pub fn png_size(png: &[u8]) -> (u32, u32) {
    assert_eq!(&png[1..4], b"PNG", "not a PNG");
    let be = |i: usize| u32::from_be_bytes([png[i], png[i + 1], png[i + 2], png[i + 3]]);
    (be(16), be(20))
}

impl Cdp {
    /// `Page.captureScreenshot` and return the decoded image bytes.
    pub async fn shot(&mut self, params: Value) -> Result<Vec<u8>, Value> {
        let r = self.page("Page.captureScreenshot", params).await?;
        Ok(b64_decode(r["data"].as_str().expect("data")))
    }
}

impl Cdp {
    /// Create a page in `context` (or the default) and return its target id and session id.
    pub async fn new_page(&mut self, url: &str, context: Option<&str>) -> (String, String) {
        let mut p = serde_json::json!({"url": url});
        if let Some(c) = context {
            p["browserContextId"] = serde_json::json!(c);
        }
        let t = self
            .call("Target.createTarget", p)
            .await
            .expect("createTarget");
        let id = t["targetId"].as_str().expect("targetId").to_string();
        let sid = format!("WFS-{id}");
        (id, sid)
    }

    /// True once the server has closed the connection (a Close frame or EOF), within `ms`.
    pub async fn closed_within(&mut self, ms: u64) -> bool {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(ms);
        loop {
            match tokio::time::timeout_at(deadline, self.ws.next()).await {
                Err(_) => return false,
                Ok(None) | Ok(Some(Err(_))) | Ok(Some(Ok(Message::Close(_)))) => return true,
                Ok(Some(Ok(Message::Text(t)))) => {
                    if let Ok(v) = serde_json::from_str::<Value>(&t) {
                        self.events.push(v);
                    }
                }
                Ok(Some(Ok(_))) => {}
            }
        }
    }
}
