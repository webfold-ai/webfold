//! Per-command latency of a CDP server over one raw WebSocket, with no client library in the way.
//!
//!   cargo run --release -- <server-binary> [--repeats 20] [--json out.json]
//!
//! Starts `<server-binary> headless serve <port>`, serves generated table pages from a loopback fixture server,
//! and times each command on its own: target creation, navigation of pages of 0 to 8,000 rows, trivial and
//! DOM-reading evaluations, `DOM.getDocument`, and target closing. Medians over the repeats, in milliseconds.
//! The point is to separate the engine's cost from a client library's (Python Playwright adds about 5 ms per call).
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;

fn page(rows: usize) -> Vec<u8> {
    let mut s = String::from("<!doctype html><title>Q</title><table><tbody>");
    for i in 0..rows {
        s.push_str(&format!("<tr><td>item-{i:04}</td><td>{}</td></tr>", i * 7 % 1000));
    }
    s.push_str("</tbody></table>");
    s.into_bytes()
}

fn fixture() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for conn in l.incoming().flatten() {
            std::thread::spawn(move || {
                let mut c = conn;
                let _ = c.set_nodelay(true);
                let mut pending: Vec<u8> = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    // a request is complete at its blank line; one may arrive in several segments
                    while !pending.windows(4).any(|w| w == b"\r\n\r\n") {
                        let Ok(n) = c.read(&mut buf) else { return };
                        if n == 0 {
                            return;
                        }
                        pending.extend_from_slice(&buf[..n]);
                    }
                    let end = pending.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
                    let req = String::from_utf8_lossy(&pending[..end]).into_owned();
                    pending.drain(..end);
                    let path = req.split_whitespace().nth(1).unwrap_or("/");
                    let rows = path.strip_prefix("/r").and_then(|r| r.parse().ok()).unwrap_or(0);
                    let body = page(rows);
                    let head = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n", body.len());
                    let mut out = head.into_bytes();
                    out.extend_from_slice(&body);
                    if c.write_all(&out).is_err() {
                        return;
                    }
                }
            });
        }
    });
    port
}

struct Cdp {
    ws: tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    next: u64,
}

impl Cdp {
    async fn call(&mut self, method: &str, params: Value, session: Option<&str>) -> (Value, f64) {
        self.next += 1;
        let id = self.next;
        let mut m = json!({"id": id, "method": method, "params": params});
        if let Some(s) = session {
            m["sessionId"] = json!(s);
        }
        let t = Instant::now();
        self.ws.send(Message::Text(m.to_string())).await.expect("send");
        loop {
            let Message::Text(t_) = self.ws.next().await.expect("open").expect("frame") else { continue };
            let v: Value = serde_json::from_str(&t_).expect("json");
            if v["id"] == id {
                return (v, t.elapsed().as_secs_f64() * 1000.0);
            }
        }
    }
}

fn median(v: &mut Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bin = args.get(1).expect("usage: webfold-cdp-latency <server-binary> [--repeats N] [--json out]");
    let flag = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let repeats: usize = flag("--repeats").and_then(|r| r.parse().ok()).unwrap_or(20);
    let web = fixture();
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut child: Child = Command::new(bin).args(["headless", "serve", &port.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("spawn server");
    let url = format!("ws://127.0.0.1:{port}");
    let ws = loop {
        match tokio_tungstenite::connect_async(format!("{url}/devtools/browser")).await {
            Ok((ws, _)) => break ws,
            Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    };
    let mut c = Cdp { ws, next: 0 };
    let mut rows: Vec<(String, Vec<f64>)> = Vec::new();
    let rec = |name: &str, ms: f64, rows: &mut Vec<(String, Vec<f64>)>| match rows.iter_mut().find(|(n, _)| n == name) {
        Some((_, v)) => v.push(ms),
        None => rows.push((name.to_string(), vec![ms])),
    };
    for _ in 0..repeats {
        let (r, ms) = c.call("Target.createTarget", json!({"url": "about:blank"}), None).await;
        rec("Target.createTarget", ms, &mut rows);
        let tid = r["result"]["targetId"].as_str().expect("targetId").to_string();
        let (a, _) = c.call("Target.attachToTarget", json!({"targetId": tid, "flatten": true}), None).await;
        let sid = a["result"]["sessionId"].as_str().expect("sessionId").to_string();
        c.call("Page.enable", json!({}), Some(&sid)).await;
        for n in [0usize, 100, 2000, 8000] {
            let (_, ms) = c.call("Page.navigate", json!({"url": format!("http://127.0.0.1:{web}/r{n}")}), Some(&sid)).await;
            rec(&format!("Page.navigate, {n} rows"), ms, &mut rows);
            let (_, ms) = c.call("Runtime.evaluate", json!({"expression": "1+1"}), Some(&sid)).await;
            rec(&format!("Runtime.evaluate 1+1, {n}-row page"), ms, &mut rows);
        }
        let (r, ms) = c.call("Runtime.evaluate", json!({"expression": "Array.from(document.querySelectorAll('tr td:first-child')).map(e=>e.textContent)", "returnByValue": true}), Some(&sid)).await;
        assert_eq!(r["result"]["result"]["value"].as_array().map(Vec::len), Some(8000), "the 8,000 first cells");
        rec("Runtime.evaluate, read 8,000 cells", ms, &mut rows);
        for depth in [0i64, 1, -1] {
            let (r, ms) = c.call("DOM.getDocument", json!({"depth": depth}), Some(&sid)).await;
            assert!(r["result"]["root"]["nodeId"].is_u64(), "getDocument answered: {r}");
            rec(&format!("DOM.getDocument depth {depth}, 8,000 rows"), ms, &mut rows);
        }
        let (_, ms) = c.call("Target.closeTarget", json!({"targetId": tid}), None).await;
        rec("Target.closeTarget", ms, &mut rows);
    }
    let _ = child.kill();
    let mut out = serde_json::Map::new();
    for (name, v) in rows.iter_mut() {
        let m = median(v);
        println!("{name:42} {m:8.2} ms  (n={})", v.len());
        out.insert(name.clone(), json!({"median_ms": (m * 100.0).round() / 100.0, "n": v.len()}));
    }
    if let Some(p) = flag("--json") {
        std::fs::write(p, serde_json::to_string_pretty(&Value::Object(out)).unwrap()).unwrap();
    }
}
