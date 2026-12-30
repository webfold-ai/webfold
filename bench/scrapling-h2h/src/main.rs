//! webfold against Scrapling on local fixtures. See README.md.
//!
//!   WEBFOLD_BIN=… SCRAPLING_PY=<python with scrapling[fetchers]> CHROME_BIN=<chromium> \
//!     cargo run --release -- [--n 15] [--json out.json]
//!
//! Rust owns the fixture server, the expected values, the webfold arms (the `webfold scrape` CLI, and webfold's CDP server
//! driven over one raw WebSocket) and the report. `scrapling_arm.py` is the Scrapling arm, the only Python here.
#[path = "../../provenance.rs"]
mod provenance;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;

const ROWS: usize = 2000;

fn static_page() -> Vec<u8> {
    let mut s = String::from("<!doctype html><html><head><meta charset=utf-8><title>Quarterly figures</title></head><body><nav>");
    for i in 0..20 {
        s.push_str(&format!("<a href=\"/n{i}\">nav {i}</a>"));
    }
    s.push_str("</nav><main><h1>Quarterly figures</h1><table><tbody>");
    for i in 0..ROWS {
        s.push_str(&format!("<tr><td>item-{i:04}</td><td>{}</td></tr>", i * 7 % 1000));
    }
    s.push_str("</tbody></table></main><footer><a href=/about>About</a></footer></body></html>");
    s.into_bytes()
}

const APP: &str = "<!doctype html><html><head><meta charset=utf-8><title>loading</title></head><body><ul id=rows></ul><div id=out></div><script>\
var ul=document.getElementById('rows');for(var i=0;i<200;i++){var li=document.createElement('li');li.className='row';li.textContent='row '+i;ul.appendChild(li);}\
fetch('/api/data').then(function(r){return r.json()}).then(function(d){document.getElementById('out').textContent='answer='+d.answer;document.title='app-ready'});\
</script></body></html>";

fn fixture(static_html: Vec<u8>) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for conn in l.incoming().flatten() {
            let page = static_html.clone();
            std::thread::spawn(move || {
                let mut c = conn;
                let _ = c.set_nodelay(true);
                let (mut pending, mut buf) = (Vec::<u8>::new(), [0u8; 4096]);
                loop {
                    while !pending.windows(4).any(|w| w == b"\r\n\r\n") {
                        match c.read(&mut buf) {
                            Ok(0) | Err(_) => return,
                            Ok(n) => pending.extend_from_slice(&buf[..n]),
                        }
                    }
                    let end = pending.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
                    let req = String::from_utf8_lossy(&pending[..end]).into_owned();
                    pending.drain(..end);
                    let path = req.split_whitespace().nth(1).unwrap_or("/");
                    let (body, ct): (Vec<u8>, &str) = if path.starts_with("/api") {
                        (br#"{"answer":42}"#.to_vec(), "application/json")
                    } else if path.starts_with("/app") {
                        (APP.as_bytes().to_vec(), "text/html")
                    } else {
                        (page.clone(), "text/html")
                    };
                    let mut out = format!("HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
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

fn stats(mut ms: Vec<f64>, fails: Vec<String>) -> Value {
    ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let r = |x: f64| (x * 10.0).round() / 10.0;
    json!({"n": ms.len(), "median_ms": r(ms[ms.len() / 2]), "p95_ms": r(ms[((ms.len() - 1) as f64 * 0.95) as usize]),
           "failed": fails.len(), "first_failure": fails.first()})
}

fn in_order(text: &str, items: &[String]) -> bool {
    let mut pos = 0;
    for it in items {
        match text[pos..].find(it.as_str()) {
            Some(j) => pos += j + it.len(),
            None => return false,
        }
    }
    true
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;
struct Cdp {
    ws: Ws,
    next: u64,
    session: String,
}
impl Cdp {
    async fn call(&mut self, method: &str, params: Value, session: bool) -> Value {
        self.next += 1;
        let id = self.next;
        let mut m = json!({"id": id, "method": method, "params": params});
        if session {
            m["sessionId"] = json!(self.session);
        }
        self.ws.send(Message::Text(m.to_string())).await.expect("send");
        loop {
            let Message::Text(t) = self.ws.next().await.expect("open").expect("frame") else { continue };
            let v: Value = serde_json::from_str(&t).unwrap();
            if v["id"] == id {
                return v;
            }
        }
    }
    async fn eval(&mut self, expr: &str) -> Value {
        self.call("Runtime.evaluate", json!({"expression": expr, "returnByValue": true}), true).await["result"]["result"]["value"].clone()
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let flag = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let n: usize = flag("--n").and_then(|v| v.parse().ok()).unwrap_or(15);
    let wf = std::env::var("WEBFOLD_BIN").expect("WEBFOLD_BIN");
    assert!(n > 0, "--n must be positive");
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let provenance = provenance::require_current(&wf, &root).unwrap_or_else(|e| panic!("Refusing stale/unverified Webfold binary: {e}"));
    let py = std::env::var("SCRAPLING_PY").unwrap_or_else(|_| "python3".into());
    let chrome = std::env::var("CHROME_BIN").unwrap_or_default();
    let page = static_page();
    let port = fixture(page.clone());
    let base = format!("http://127.0.0.1:{port}");
    let tmp = std::env::temp_dir().join(format!("webfold-scrapling-h2h-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let html_path = tmp.join("static.html");
    std::fs::write(&html_path, &page).unwrap();
    let expect: Vec<String> = (0..ROWS).map(|i| format!("item-{i:04}")).collect();

    let mut res = json!({"fixture_rows": ROWS, "static_bytes": page.len(), "webfold_provenance": provenance});
    let t = Instant::now();
    for _ in 0..5 {
        let _ = Command::new(&py).args(["-c", "import scrapling.parser"]).output();
    }
    res["python_import_scrapling_ms"] = json!((t.elapsed().as_secs_f64() * 200.0 * 10.0).round() / 10.0);

    // Scrapling arm
    let arm = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("scrapling_arm.py");
    let out = Command::new(&py).arg(&arm).args([&base, &html_path.display().to_string(), &n.to_string(), &chrome]).stderr(Stdio::inherit()).output().expect("run scrapling arm");
    res["scrapling"] = serde_json::from_slice(out.stdout.split(|b| *b == b'\n').filter(|l| !l.is_empty()).last().unwrap_or(b"null")).unwrap_or_else(|_| json!({"error": String::from_utf8_lossy(&out.stdout).chars().take(400).collect::<String>()}));

    // webfold parse: the CLI, a process per document
    let (mut ms, mut fails) = (Vec::new(), Vec::new());
    for _ in 0..n {
        let t = Instant::now();
        let o = Command::new(&wf).args(["scrape", &html_path.display().to_string()]).output().expect("scrape");
        ms.push(t.elapsed().as_secs_f64() * 1000.0);
        let md = String::from_utf8_lossy(&o.stdout);
        if !(md.contains("Quarterly figures") && in_order(&md, &expect)) {
            fails.push(format!("rows missing or out of order ({} bytes)", md.len()));
        }
    }
    let parse = stats(ms, fails);

    // webfold fetch and dynamic: its CDP server over one raw WebSocket
    let cdp_port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut server = Command::new(&wf).args(["headless", "serve", &cdp_port.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("serve");
    let deadline = Instant::now() + Duration::from_secs(20);
    let ws = loop {
        if Instant::now() > deadline || server.try_wait().expect("server status").is_some() {
            let _ = server.kill();
            let _ = server.wait();
            panic!("Webfold CDP server did not become ready");
        }
        match tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{cdp_port}/devtools/browser")).await {
            Ok((ws, _)) => break ws,
            Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    };
    let mut c = Cdp { ws, next: 0, session: String::new() };
    let (mut f_ms, mut f_fail, mut d_ms, mut d_fail) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for _ in 0..n {
        let t = Instant::now();
        let tid = c.call("Target.createTarget", json!({"url": "about:blank"}), false).await["result"]["targetId"].as_str().unwrap().to_string();
        c.session = c.call("Target.attachToTarget", json!({"targetId": tid, "flatten": true}), false).await["result"]["sessionId"].as_str().unwrap().to_string();
        c.call("Page.enable", json!({}), true).await;
        c.call("Page.navigate", json!({"url": format!("{base}/static")}), true).await;
        let got = c.eval("[document.title, Array.from(document.querySelectorAll('tr td:first-child')).map(e=>e.textContent), document.querySelectorAll('a').length]").await;
        f_ms.push(t.elapsed().as_secs_f64() * 1000.0);
        let ok = got[0] == "Quarterly figures" && got[1].as_array().is_some_and(|r| r.len() == ROWS && r.iter().zip(&expect).all(|(a, b)| a == b)) && got[2] == 21;
        if !ok {
            f_fail.push(format!("title={} cells={} links={}", got[0], got[1].as_array().map_or(0, Vec::len), got[2]));
        }
        c.call("Target.closeTarget", json!({"targetId": tid}), false).await;

        let t = Instant::now();
        let tid = c.call("Target.createTarget", json!({"url": "about:blank"}), false).await["result"]["targetId"].as_str().unwrap().to_string();
        c.session = c.call("Target.attachToTarget", json!({"targetId": tid, "flatten": true}), false).await["result"]["sessionId"].as_str().unwrap().to_string();
        c.call("Page.enable", json!({}), true).await;
        c.call("Page.navigate", json!({"url": format!("{base}/app")}), true).await;
        let mut got = Value::Null;
        for _ in 0..200 {
            got = c.eval("document.title==='app-ready'?[document.querySelectorAll('li.row').length, document.getElementById('out').textContent]:null").await;
            if !got.is_null() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        d_ms.push(t.elapsed().as_secs_f64() * 1000.0);
        if !(got[0] == 200 && got[1] == "answer=42") {
            d_fail.push(format!("got {got}"));
        }
        c.call("Target.closeTarget", json!({"targetId": tid}), false).await;
    }
    let _ = server.kill();
    let _ = server.wait();
    res["webfold"] = json!({
        "parse (CLI, a process per document)": parse,
        "fetch (CDP server, raw WebSocket)": stats(f_ms, f_fail),
        "dynamic (CDP server, raw WebSocket)": stats(d_ms, d_fail),
    });
    println!("{}", serde_json::to_string_pretty(&res).unwrap());
    if let Some(p) = flag("--json") {
        std::fs::write(p, serde_json::to_string_pretty(&res).unwrap()).unwrap();
    }
}
