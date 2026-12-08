//! Boot a page in a running `webfold headless serve` over CDP and report how far it gets.
//!
//! usage: gui_boot_probe <ws-endpoint> <page-url> [settle-ms [screenshot-b64-path [setup-js [read-js ...]]]]
//!
//! Prints: the lifecycle events, every `Runtime.exceptionThrown` / console error, the `Network.requestWillBeSent`
//! URLs, and DOM facts read with `Runtime.evaluate` (body text length, element count, whether the document hydrated).
//! It is the probe behind docs/engine-gaps/: a real SvelteKit single-page app is the workload.
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

struct Cdp {
    ws: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    next: u64,
    events: Vec<Value>,
    session: Option<String>,
}

impl Cdp {
    async fn send(&mut self, method: &str, params: Value, page: bool) -> Result<Value, Value> {
        let id = self.next;
        self.next += 1;
        let mut msg = json!({"id": id, "method": method, "params": params});
        if page {
            msg["sessionId"] = json!(self.session.clone().expect("session"));
        }
        self.ws
            .send(Message::Text(msg.to_string()))
            .await
            .expect("send");
        loop {
            let frame = tokio::time::timeout(std::time::Duration::from_secs(60), self.ws.next())
                .await
                .unwrap_or_else(|_| panic!("timeout waiting for {method}"))
                .expect("open")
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

    async fn settle(&mut self, ms: u64) {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(ms);
        while let Ok(Some(Ok(Message::Text(t)))) =
            tokio::time::timeout_at(deadline, self.ws.next()).await
        {
            if let Ok(v) = serde_json::from_str::<Value>(&t) {
                self.events.push(v);
            }
        }
    }

    async fn eval(&mut self, expression: &str) -> Value {
        match self
            .send(
                "Runtime.evaluate",
                json!({"expression": expression, "returnByValue": true}),
                true,
            )
            .await
        {
            Ok(r) => r["result"]["value"].clone(),
            Err(e) => json!({"evaluate_error": e}),
        }
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let ws = args.get(1).expect("usage: gui_boot_probe <ws> <url> [ms]");
    let url = args.get(2).expect("usage: gui_boot_probe <ws> <url> [ms]");
    let settle: u64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(8000);
    let (stream, _) = tokio_tungstenite::connect_async(ws.as_str())
        .await
        .expect("ws connect");
    let mut c = Cdp {
        ws: stream,
        next: 1,
        events: Vec::new(),
        session: None,
    };
    c.send(
        "Target.setAutoAttach",
        json!({"autoAttach": true, "flatten": true, "waitForDebuggerOnStart": false}),
        false,
    )
    .await
    .expect("autoattach");
    let t = c
        .send("Target.createTarget", json!({"url": "about:blank"}), false)
        .await
        .expect("createTarget");
    c.session = Some(format!("WFS-{}", t["targetId"].as_str().expect("targetId")));
    for m in [
        "Page.enable",
        "Runtime.enable",
        "Network.enable",
        "Log.enable",
    ] {
        let _ = c.send(m, json!({}), true).await;
    }
    let nav = c.send("Page.navigate", json!({"url": url}), true).await;
    println!("navigate: {nav:?}");
    c.settle(settle).await;

    // optional: `setup` JS (arg 5) run after the first settle, then more settling, so a promise it starts can finish
    if let Some(setup) = args.get(5) {
        println!("setup: {}", c.eval(setup).await);
        c.settle(settle.min(4000)).await;
    }
    println!("--- events ---");
    for e in &c.events {
        let m = e["method"].as_str().unwrap_or("?");
        match m {
            "Page.lifecycleEvent" => println!("lifecycle {}", e["params"]["name"]),
            "Runtime.exceptionThrown" => println!(
                "EXCEPTION {}",
                e["params"]["exceptionDetails"]["exception"]["description"]
                    .as_str()
                    .or(e["params"]["exceptionDetails"]["text"].as_str())
                    .unwrap_or("?")
            ),
            "Runtime.consoleAPICalled" => println!(
                "console.{} {}",
                e["params"]["type"].as_str().unwrap_or("?"),
                e["params"]["args"]
                    .as_array()
                    .map(|a| a
                        .iter()
                        .map(|x| x["value"]
                            .as_str()
                            .map(str::to_string)
                            .unwrap_or_else(|| x["description"].to_string()))
                        .collect::<Vec<_>>()
                        .join(" "))
                    .unwrap_or_default()
            ),
            "Network.requestWillBeSent" => println!(
                "request {} {}",
                e["params"]["request"]["method"].as_str().unwrap_or("?"),
                e["params"]["request"]["url"].as_str().unwrap_or("?")
            ),
            "Network.responseReceived" => println!(
                "response {} {}",
                e["params"]["response"]["status"],
                e["params"]["response"]["url"].as_str().unwrap_or("?")
            ),
            _ => {}
        }
    }
    println!("--- dom ---");
    for (name, expr) in [
        ("readyState", "document.readyState"),
        ("title", "document.title"),
        ("body.innerText.length", "document.body ? document.body.innerText.length : -1"),
        ("body.children", "document.body ? document.body.children.length : -1"),
        (
            "body attributes",
            "document.body ? Array.from(document.body.attributes).map(function(a){return a.name+'='+a.value}).join(' ') : ''",
        ),
        ("all elements", "document.querySelectorAll('*').length"),
        ("buttons", "document.querySelectorAll('button').length"),
        ("links", "document.querySelectorAll('a').length"),
        ("body.innerText[0..400]", "document.body ? document.body.innerText.slice(0, 400) : ''"),
        (
            "typeof __sveltekit_*",
            "Object.keys(globalThis).filter(function(k){return k.indexOf('__sveltekit')===0}).join(',')",
        ),
        ("currentScript outside a script", "String(document.currentScript)"),
    ] {
        println!("{name}: {}", c.eval(expr).await);
    }
    for (i, expr) in args.iter().skip(6).enumerate() {
        println!("read[{i}] {expr}: {}", c.eval(expr).await);
    }
    if let Ok(s) = c
        .send("Page.captureScreenshot", json!({"format": "png"}), true)
        .await
    {
        let n = s["data"].as_str().map(str::len).unwrap_or(0);
        println!("screenshot: base64 length {n}");
        if let (Some(path), Some(data)) = (args.get(4), s["data"].as_str()) {
            std::fs::write(path, data).expect("write screenshot (base64)");
        }
    } else {
        println!("screenshot: Page.captureScreenshot failed");
    }
}
