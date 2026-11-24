//! Network robustness lane: webfold's WebSocket and EventSource under faultbox toxics.
//! Rust port of bench/tests/net-chaos/run.py. Env: WEBFOLD_BIN, FAULTBOX_BIN.
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;

type R<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const PAGE: &str = "<!doctype html><html><head><meta charset=utf-8><title>net chaos</title></head><body><p id=s>ready</p></body></html>";

fn free_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

async fn read_head(s: &mut TcpStream) -> Option<String> {
    let mut buf = Vec::new();
    let mut b = [0u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = s.read(&mut b).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&b[..n]);
        if buf.len() > 65536 {
            return None;
        }
    }
    Some(String::from_utf8_lossy(&buf).into_owned())
}

async fn page_conn(mut s: TcpStream, seen: Arc<Mutex<Vec<String>>>) {
    let Some(head) = read_head(&mut s).await else { return };
    let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
    if path.starts_with("/events") {
        let last = head
            .lines()
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.eq_ignore_ascii_case("last-event-id").then(|| v.trim().to_string())
            })
            .unwrap_or_default();
        seen.lock().unwrap().push(last.clone());
        let h = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n";
        if s.write_all(h.as_bytes()).await.is_err() {
            return;
        }
        let mut n: u64 = last.parse().unwrap_or(0);
        if s.write_all(b"retry: 200\n\n").await.is_err() {
            return;
        }
        for _ in 0..5 {
            n += 1;
            if s.write_all(format!("id: {n}\ndata: tick-{n}\n\n").as_bytes()).await.is_err() || s.flush().await.is_err() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let _ = s.shutdown().await;
        return;
    }
    let r = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{PAGE}", PAGE.len());
    let _ = s.write_all(r.as_bytes()).await;
    let _ = s.shutdown().await;
}

async fn echo_conn(s: TcpStream) {
    let Ok(mut ws) = tokio_tungstenite::accept_async(s).await else { return };
    while let Some(Ok(m)) = ws.next().await {
        if m.is_text() || m.is_binary() {
            if ws.send(m).await.is_err() {
                break;
            }
        } else if m.is_close() {
            break;
        }
    }
}

fn dechunk(mut b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let Some(p) = b.windows(2).position(|w| w == b"\r\n") else { break };
        let n = usize::from_str_radix(String::from_utf8_lossy(&b[..p]).trim(), 16).unwrap_or(0);
        if n == 0 || b.len() < p + 2 + n {
            break;
        }
        out.extend_from_slice(&b[p + 2..p + 2 + n]);
        b = &b[(p + 2 + n + 2).min(b.len())..];
    }
    out
}

/// Minimal HTTP/1.1 client for faultbox's control API (Connection: close).
async fn fb(api: &str, method: &str, path: &str, body: Option<Value>) -> R<String> {
    let work = async {
        let mut s = TcpStream::connect(api).await?;
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        let req = format!("{method} {path} HTTP/1.1\r\nHost: {api}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        s.write_all(req.as_bytes()).await?;
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).await?;
        let p = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("no http head")?;
        let head = String::from_utf8_lossy(&raw[..p]).to_string();
        let status: u16 = head.split_whitespace().nth(1).and_then(|x| x.parse().ok()).unwrap_or(0);
        let rest = &raw[p + 4..];
        let data = if head.to_ascii_lowercase().contains("transfer-encoding: chunked") { dechunk(rest) } else { rest.to_vec() };
        let text = String::from_utf8_lossy(&data).into_owned();
        if status >= 400 || status == 0 {
            return Err(format!("faultbox {method} {path}: {status} {text}").into());
        }
        Ok::<String, Box<dyn std::error::Error + Send + Sync>>(text)
    };
    tokio::time::timeout(Duration::from_secs(5), work).await.map_err(|_| "faultbox api timeout")?
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;
struct Cdp {
    ws: Ws,
    n: u64,
    events: Vec<Value>,
}

impl Cdp {
    async fn call(&mut self, method: &str, params: Value, session: Option<&str>, timeout: f64) -> R<Value> {
        self.n += 1;
        let mut msg = json!({"id": self.n, "method": method, "params": params});
        if let Some(s) = session {
            msg["sessionId"] = json!(s);
        }
        self.ws.send(Message::Text(msg.to_string())).await?;
        let end = Instant::now() + Duration::from_secs_f64(timeout);
        loop {
            let left = end.saturating_duration_since(Instant::now()).max(Duration::from_millis(10));
            let m = tokio::time::timeout(left, self.ws.next()).await.map_err(|_| format!("timeout waiting for {method}"))?;
            match m {
                Some(Ok(Message::Text(t))) => {
                    let r: Value = serde_json::from_str(&t)?;
                    if r.get("id").and_then(Value::as_u64) == Some(self.n) {
                        return Ok(r);
                    }
                    self.events.push(r);
                }
                Some(Ok(_)) => {}
                _ => return Err("cdp socket closed".into()),
            }
        }
    }
    async fn eval(&mut self, s: &str, expr: &str, timeout: f64) -> R<Value> {
        let r = self.call("Runtime.evaluate", json!({"expression": expr, "returnByValue": true, "awaitPromise": true}), Some(s), timeout).await?;
        Ok(r["result"]["result"]["value"].clone())
    }
}

struct Lane {
    cdp: Cdp,
    s: String,
    results: Vec<(String, bool)>,
}

impl Lane {
    fn check(&mut self, name: &str, ok: bool, detail: &str) {
        self.results.push((name.to_string(), ok));
        if ok {
            println!("PASS {name}");
        } else if detail.is_empty() {
            println!("FAIL {name}");
        } else {
            println!("FAIL {name}  [{detail}]");
        }
    }
    async fn ev(&mut self, expr: &str) -> R<Value> {
        let s = self.s.clone();
        self.cdp.eval(&s, expr, 10.0).await
    }
    async fn ev_t(&mut self, expr: &str, t: f64) -> R<Value> {
        let s = self.s.clone();
        self.cdp.eval(&s, expr, t).await
    }
    async fn show(&mut self, expr: &str) -> String {
        self.ev(expr).await.map(|v| v.to_string()).unwrap_or_else(|e| format!("<{e}>"))
    }
    async fn until(&mut self, expr: &str, want: impl Fn(&Value) -> bool, seconds: f64) -> R<(bool, Value)> {
        let end = Instant::now() + Duration::from_secs_f64(seconds);
        let mut last = Value::Null;
        while Instant::now() < end {
            last = self.ev_t(expr, 5.0).await?;
            if want(&last) {
                return Ok((true, last));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Ok((false, last))
    }
    async fn until_eq(&mut self, expr: &str, want: Value, seconds: f64) -> R<bool> {
        Ok(self.until(expr, |v| *v == want, seconds).await?.0)
    }
    async fn open_ws(&mut self, var: &str, url: &str) -> R<()> {
        let e = format!(
            "window.{var}L=[]; window.{var}=new WebSocket('{url}');
              {var}.onopen=function(){{{var}L.push('open')}}; {var}.onmessage=function(e){{{var}L.push('msg:'+e.data.length)}};
              {var}.onerror=function(){{{var}L.push('error')}}; {var}.onclose=function(e){{{var}L.push('close:'+e.code+':'+e.wasClean)}}; 1"
        );
        self.ev(&e).await?;
        Ok(())
    }
}

fn n_at_least(n: i64) -> impl Fn(&Value) -> bool {
    move |v| v.as_i64().unwrap_or(0) >= n
}

async fn scenarios(l: &mut Lane, api: &str, p_page: u16, p_ws: u16, seen: &Arc<Mutex<Vec<String>>>) -> R<()> {
    let ws_url = format!("ws://127.0.0.1:{p_ws}/");
    let toxic = |proxy: &'static str, kind: &'static str, attrs: Value| {
        let api = api.to_string();
        async move { fb(&api, "POST", &format!("/proxies/{proxy}/toxics"), Some(json!({"type": kind, "attributes": attrs, "toxicity": 1.0}))).await }
    };
    let clear = |proxy: &'static str, kind: &'static str| {
        let api = api.to_string();
        async move {
            let v: Value = serde_json::from_str(&fb(&api, "GET", &format!("/proxies/{proxy}/toxics"), None).await?)?;
            for t in v["toxics"].as_array().cloned().unwrap_or_default() {
                let name = t["name"].as_str().unwrap_or("");
                if name.starts_with(kind) {
                    fb(&api, "DELETE", &format!("/proxies/{proxy}/toxics/{name}"), None).await?;
                }
            }
            Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
        }
    };
    let has_open = "aL.indexOf('open')>=0";

    // baseline
    l.open_ws("a", &ws_url).await?;
    let ok = l.until_eq(has_open, json!(true), 5.0).await?;
    l.check("websocket opens through the proxy", ok, "");
    l.ev("a.send('hello')").await?;
    let (ok, v) = l.until("aL.indexOf('msg:5')>=0", |v| *v == json!(true), 5.0).await?;
    l.check("websocket echoes", ok, &v.to_string());

    // latency
    toxic("ws", "latency", json!({"latency": 400, "jitter": 0})).await?;
    let t0 = Instant::now();
    l.open_ws("b", &ws_url).await?;
    let ok = l.until_eq("bL.indexOf('open')>=0", json!(true), 8.0).await?;
    let took = t0.elapsed().as_secs_f64();
    l.check("latency: the handshake completes, late", ok && took >= 0.35, &format!("{took:.2}s"));
    l.ev("b.send('slow')").await?;
    let ok = l.until_eq("bL.indexOf('msg:4')>=0", json!(true), 8.0).await?;
    let d = l.show("bL").await;
    l.check("latency: the echo arrives", ok, &d);
    let log = l.ev("bL").await?;
    let bad = log.as_array().cloned().unwrap_or_default().iter().any(|x| x.as_str().map_or(false, |x| x == "error" || x.starts_with("close")));
    l.check("latency: no error or close event", !bad, "");
    clear("ws", "latency").await?;

    // reset
    toxic("ws", "reset_peer", json!({})).await?;
    l.open_ws("c", &ws_url).await?;
    let (ok, _) = l.until("cL.filter(function(x){return x.indexOf('close:')==0}).length", n_at_least(1), 8.0).await?;
    let d = l.show("cL").await;
    l.check("reset: the page sees close", ok, &d);
    let log: Vec<String> = l.ev("cL").await?.as_array().cloned().unwrap_or_default().iter().filter_map(|x| x.as_str().map(String::from)).collect();
    let good = !log.iter().any(|x| x == "open") && log.iter().any(|x| x == "error") && log.iter().any(|x| x.starts_with("close:1006:false"));
    l.check("reset: never opened, error then unclean close 1006", good, &format!("{log:?}"));
    let rs = l.ev("c.readyState").await?;
    l.check("reset: readyState is CLOSED", rs == json!(3), "");
    let t0 = Instant::now();
    let alive = l.ev_t("1+1", 2.0).await?;
    l.check("reset: the CDP connection stays responsive", alive == json!(2) && t0.elapsed().as_secs_f64() < 1.0, "");
    clear("ws", "reset_peer").await?;

    // recovery
    l.open_ws("d", &ws_url).await?;
    l.until_eq("dL.indexOf('open')>=0", json!(true), 5.0).await?;
    l.ev("d.send('again')").await?;
    let ok = l.until_eq("dL.indexOf('msg:5')>=0", json!(true), 5.0).await?;
    l.check("recovery: a new websocket works once the toxic is removed", ok, "");

    // stall
    toxic("ws", "timeout", json!({"timeout": 1500})).await?;
    l.open_ws("e", &ws_url).await?;
    let t0 = Instant::now();
    let alive = l.ev_t("document.title", 2.0).await?;
    l.check("stall: other commands still answer meanwhile", alive == json!("net chaos") && t0.elapsed().as_secs_f64() < 1.0, &alive.to_string());
    let ok = l.until_eq("e.readyState", json!(3), 12.0).await?;
    let d = format!("readyState {} {}", l.show("e.readyState").await, l.show("eL").await);
    l.check("stall: the socket ends rather than hanging", ok, &d);
    clear("ws", "timeout").await?;

    // close() while CONNECTING
    toxic("ws", "latency", json!({"latency": 3000, "jitter": 0})).await?;
    l.open_ws("f", &ws_url).await?;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let state = l.ev("f.readyState").await?;
    l.check("slow handshake: the socket stays CONNECTING", state == json!(0), &state.to_string());
    l.ev("f.close()").await?;
    let ok = l.until_eq("f.readyState", json!(3), 5.0).await?;
    let d = l.show("fL").await;
    l.check("slow handshake: close() while CONNECTING ends the socket", ok, &d);
    clear("ws", "latency").await?;

    // bandwidth
    toxic("ws", "bandwidth", json!({"rate": 1})).await?;
    l.open_ws("g", &ws_url).await?;
    let ok = l.until_eq("gL.indexOf('open')>=0", json!(true), 10.0).await?;
    l.ev("g.send(new Array(2001).join('x')); 1").await?;
    let ok2 = l.until_eq("gL.indexOf('msg:2000')>=0", json!(true), 30.0).await?;
    let d = l.show("gL").await;
    l.check("bandwidth: 2000 bytes through a 1 KB/s link complete", ok && ok2, &d);
    clear("ws", "bandwidth").await?;

    // EventSource
    let ticks_expr = "E.filter(function(x){return x.indexOf('tick-')==0}).length";
    let errs_expr = "E.filter(function(x){return x.indexOf('error')==0}).length";
    l.ev(&format!(
        "window.E=[]; window.es=new EventSource('http://127.0.0.1:{p_page}/events');
          es.onopen=function(){{E.push('open')}}; es.onmessage=function(e){{E.push(e.data)}}; es.onerror=function(){{E.push('error:'+es.readyState)}}; 1"
    ))
    .await?;
    let (ok, _) = l.until(ticks_expr, n_at_least(12), 10.0).await?;
    let d = l.show("E").await;
    l.check("eventsource: keeps going across the server closing each stream", ok, &d);
    let before = seen.lock().unwrap().len();
    let errors0 = l.ev(errs_expr).await?.as_i64().unwrap_or(0);
    toxic("page", "reset_peer", json!({})).await?;
    let (ok, _) = l.until(errs_expr, n_at_least(errors0 + 3), 15.0).await?;
    let d = l.show("E").await;
    l.check("eventsource: repeated reconnect failures raise error events, not a hang", ok, &d);
    let rs = l.ev("es.readyState").await?;
    l.check("eventsource: stays CONNECTING (retrying), not CLOSED", rs == json!(0) || rs == json!(1), &rs.to_string());
    let mark = l.ev(ticks_expr).await?.as_i64().unwrap_or(0);
    clear("page", "reset_peer").await?;
    let (ok, v) = l.until(ticks_expr, move |v| v.as_i64().unwrap_or(0) > mark, 10.0).await?;
    let d = format!("{mark} -> {v} {}", l.show("E").await);
    l.check("eventsource: resumes once the toxic is removed", ok, &d);
    let all = seen.lock().unwrap().clone();
    let resumed = all[before.min(all.len())..].iter().filter(|i| !i.is_empty()).count();
    let d = format!("{all:?} before={before} E={}", l.show("E").await);
    l.check("eventsource: the reconnect carries Last-Event-ID", resumed >= 1, &d);
    let ids: Vec<i64> = l
        .ev("E.filter(function(x){return x.indexOf('tick-')==0})")
        .await?
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|x| x.as_str()?.split('-').nth(1)?.parse().ok())
        .collect();
    let strictly_up = ids.windows(2).all(|w| w[0] < w[1]);
    l.check("eventsource: ids only go forward across the failures", strictly_up, &format!("{ids:?}"));
    l.ev("es.close(); 1").await?;
    let rs = l.ev("es.readyState").await?;
    l.check("eventsource: close() leaves readyState CLOSED", rs == json!(2), "");

    // network events
    let methods: Vec<String> = l.cdp.events.iter().filter_map(|e| e["method"].as_str().map(String::from)).collect();
    for m in [
        "Network.webSocketCreated",
        "Network.webSocketHandshakeResponseReceived",
        "Network.webSocketFrameSent",
        "Network.webSocketFrameReceived",
        "Network.webSocketClosed",
        "Network.eventSourceMessageReceived",
    ] {
        let ok = methods.iter().any(|x| x == m);
        l.check(&format!("events: {m}"), ok, "");
    }
    Ok(())
}

fn spawn(bin: &str, args: &[&str]) -> Child {
    Command::new(bin).args(args).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap_or_else(|e| {
        eprintln!("cannot start {bin}: {e}");
        std::process::exit(2)
    })
}

#[tokio::main]
async fn main() {
    let webfold = std::env::var("WEBFOLD_BIN").unwrap_or_else(|_| "webfold".into());
    let faultbox = std::env::var("FAULTBOX_BIN").unwrap_or_else(|_| "faultbox".into());
    let (page_port, ws_port, fb_api, p_page, p_ws, cdp_port) = (free_port(), free_port(), free_port(), free_port(), free_port(), free_port());
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let pl = TcpListener::bind(("127.0.0.1", page_port)).await.unwrap();
    let seen2 = seen.clone();
    tokio::spawn(async move {
        loop {
            if let Ok((s, _)) = pl.accept().await {
                tokio::spawn(page_conn(s, seen2.clone()));
            }
        }
    });
    let wl = TcpListener::bind(("127.0.0.1", ws_port)).await.unwrap();
    tokio::spawn(async move {
        loop {
            if let Ok((s, _)) = wl.accept().await {
                tokio::spawn(echo_conn(s));
            }
        }
    });
    let api = format!("127.0.0.1:{fb_api}");
    let mut procs = vec![spawn(&faultbox, &["serve", "--listen", &api]), spawn(&webfold, &["headless", "serve", &cdp_port.to_string()])];

    let run = async {
        for _ in 0..100 {
            if fb(&api, "GET", "/version", None).await.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        fb(&api, "POST", "/proxies", Some(json!({"name": "page", "listen": format!("127.0.0.1:{p_page}"), "upstream": format!("127.0.0.1:{page_port}"), "enabled": true}))).await?;
        fb(&api, "POST", "/proxies", Some(json!({"name": "ws", "listen": format!("127.0.0.1:{p_ws}"), "upstream": format!("127.0.0.1:{ws_port}"), "enabled": true}))).await?;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let mut cws = None;
        for _ in 0..100 {
            match tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{cdp_port}/devtools/browser/x")).await {
                Ok((w, _)) => {
                    cws = Some(w);
                    break;
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        }
        let mut cdp = Cdp { ws: cws.ok_or("cannot connect to webfold CDP")?, n: 0, events: vec![] };
        let t = cdp.call("Target.createTarget", json!({"url": "about:blank"}), None, 10.0).await?;
        let a = cdp.call("Target.attachToTarget", json!({"targetId": t["result"]["targetId"], "flatten": true}), None, 10.0).await?;
        let s = a["result"]["sessionId"].as_str().ok_or("no sessionId")?.to_string();
        for m in ["Page.enable", "Runtime.enable", "Network.enable"] {
            cdp.call(m, json!({}), Some(&s), 10.0).await?;
        }
        cdp.call("Page.navigate", json!({"url": format!("http://127.0.0.1:{p_page}/")}), Some(&s), 10.0).await?;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let mut lane = Lane { cdp, s, results: vec![] };
        let r = scenarios(&mut lane, &api, p_page, p_ws, &seen).await;
        Ok::<(Lane, R<()>), Box<dyn std::error::Error + Send + Sync>>((lane, r))
    }
    .await;

    for p in procs.iter_mut() {
        let _ = p.kill();
        let _ = p.wait();
    }
    let (results, err) = match run {
        Ok((l, r)) => (l.results, r.err()),
        Err(e) => (vec![], Some(e)),
    };
    if let Some(e) = &err {
        println!("FAIL lane aborted: {e}");
    }
    let failed = results.iter().filter(|r| !r.1).count();
    println!("\n{}/{} passed", results.len() - failed, results.len());
    std::process::exit(if failed > 0 || err.is_some() { 1 } else { 0 });
}
