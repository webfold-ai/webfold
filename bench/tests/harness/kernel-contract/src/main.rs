//! Kernel's CDP-endpoint contract, run against webfold and Chrome for Testing.
//! Rust port of bench/tests/kernel-contract/{run.sh,contract.py}. Ported from kernel/kernel-images server/e2e:
//! TestCDPProxyJSONEndpoints, TestAgentBrowserCDPProxy and the CDP reconnect test.
//!
//! usage: kernel-contract [webfold|chrome ...]     (default: both, in that order)
//! env:   WEBFOLD_BIN, CHROME_BIN, AGENT_BROWSER_BIN (defaults: bench/tests/lexbench/build_artifacts + node_modules)
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::{Child, Command};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;

type E = Box<dyn std::error::Error + Send + Sync>;
type R<T> = Result<T, E>;
const FIXTURE_HTML: &str = "<!doctype html><title>Example Domain</title><h1>Example Domain</h1><p>kernel-fixture</p>";

struct Ctx {
    fails: u32,
    total: u32,
}
impl Ctx {
    fn check(&mut self, name: &str, ok: bool, detail: &str) {
        self.total += 1;
        if !ok {
            self.fails += 1;
        }
        let d = if detail.is_empty() { String::new() } else { format!(" -- {detail}") };
        println!("{} {name}{d}", if ok { "PASS" } else { "FAIL" });
    }
}

async fn http(method: &str, port: u16, path: &str) -> R<(u16, String)> {
    let work = async {
        let mut s = TcpStream::connect(("127.0.0.1", port)).await?;
        let req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        s.write_all(req.as_bytes()).await?;
        // Chrome ignores `Connection: close` and keeps the socket open, so read by Content-Length, not to EOF.
        let mut raw = Vec::new();
        let mut buf = [0u8; 8192];
        let (head, body_start) = loop {
            if let Some(p) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                break (String::from_utf8_lossy(&raw[..p]).to_string(), p + 4);
            }
            let n = s.read(&mut buf).await?;
            if n == 0 {
                return Err("no http head".into());
            }
            raw.extend_from_slice(&buf[..n]);
        };
        let lower = head.to_ascii_lowercase();
        let status: u16 = head.split_whitespace().nth(1).and_then(|x| x.parse().ok()).unwrap_or(0);
        let clen = lower.lines().find_map(|l| l.strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok()));
        let chunked = lower.contains("transfer-encoding: chunked");
        loop {
            let have = raw.len() - body_start;
            let done = match (clen, chunked) {
                (Some(n), _) => have >= n,
                (None, true) => raw.ends_with(b"0\r\n\r\n"),
                _ => false,
            };
            if done {
                break;
            }
            let n = s.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&buf[..n]);
        }
        let mut body = raw[body_start..].to_vec();
        if let Some(n) = clen {
            body.truncate(n);
        }
        if chunked {
            body = dechunk(&body);
        }
        if status >= 400 {
            return Err(format!("HTTP {status}").into());
        }
        Ok::<_, E>((status, String::from_utf8_lossy(&body).into_owned()))
    };
    timeout(Duration::from_secs(10), work).await.map_err(|_| "http timeout")?
}

fn dechunk(mut b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(p) = b.windows(2).position(|w| w == b"\r\n") {
        let n = usize::from_str_radix(String::from_utf8_lossy(&b[..p]).trim(), 16).unwrap_or(0);
        if n == 0 || b.len() < p + 2 + n {
            break;
        }
        out.extend_from_slice(&b[p + 2..p + 2 + n]);
        b = &b[(p + 2 + n + 2).min(b.len())..];
    }
    out
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;
async fn ws_connect(url: &str) -> R<Ws> {
    // tungstenite sends no Origin header, which Chrome needs without --remote-allow-origins (python: suppress_origin=True)
    Ok(timeout(Duration::from_secs(10), tokio_tungstenite::connect_async(url)).await.map_err(|_| "ws connect timeout")??.0)
}
async fn rpc(ws: &mut Ws, id: u64, method: &str, params: Value) -> R<Value> {
    ws.send(Message::Text(json!({"id": id, "method": method, "params": params}).to_string())).await?;
    loop {
        match timeout(Duration::from_secs(10), ws.next()).await.map_err(|_| "ws recv timeout")? {
            Some(Ok(Message::Text(t))) => {
                let d: Value = serde_json::from_str(&t)?;
                if d.get("id").and_then(Value::as_u64) == Some(id) {
                    return Ok(d);
                }
            }
            Some(Ok(_)) => {}
            _ => return Err("ws closed".into()),
        }
    }
}

fn trunc(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

async fn contract(port: u16, fixture: &str, ab: &Path) -> u32 {
    let mut c = Ctx { fails: 0, total: 0 };
    let base = format!("http://127.0.0.1:{port}");

    // --- /json endpoints (TestCDPProxyJSONEndpoints)
    let pre: R<()> = async {
        let (_, body) = http("GET", port, "/json/list").await?;
        let v: Value = serde_json::from_str(&body)?;
        if v.as_array().map_or(true, |a| a.is_empty()) {
            http("PUT", port, "/json/new?about:blank").await?; // Kernel's container always has a page open
        }
        Ok(())
    }
    .await;
    if let Err(e) = pre {
        c.check("json/list reachable", false, &e.to_string());
        return 1;
    }
    for path in ["/json", "/json/list"] {
        let r: R<()> = async {
            let (st, body) = http("GET", port, path).await?;
            let v: Value = serde_json::from_str(&body)?;
            let arr = v.as_array();
            let ok = st == 200 && arr.map_or(false, |a| !a.is_empty());
            c.check(&format!("{path} returns a non-empty JSON array"), ok, &format!("status {st}, {} targets", arr.map_or("?".into(), |a| a.len().to_string())));
            let urls: Vec<String> = arr.cloned().unwrap_or_default().iter().filter_map(|t| t.get("webSocketDebuggerUrl")).map(|u| u.as_str().unwrap_or("").to_string()).collect();
            let all = urls.iter().filter(|u| !u.is_empty()).all(|u| u.contains(&format!(":{port}/")));
            c.check(&format!("{path} webSocketDebuggerUrl points at the port the client used"), all, &format!("{:?}", urls.first().into_iter().collect::<Vec<_>>()));
            Ok(())
        }
        .await;
        if let Err(e) = r {
            c.check(path, false, &e.to_string());
        }
    }

    let browser_ws: String;
    let r: R<String> = async {
        let (st, body) = http("GET", port, "/json/version").await?;
        let v: Value = serde_json::from_str(&body)?;
        let ws = v["webSocketDebuggerUrl"].as_str().unwrap_or("").to_string();
        let truthy = |k: &str| v.get(k).and_then(Value::as_str).map_or(false, |s| !s.is_empty());
        let ok = st == 200 && v.is_object() && truthy("Browser") && truthy("Protocol-Version") && ws.contains(&format!(":{port}/"));
        c.check("json/version is an object with Browser, Protocol-Version and a ws URL on the right port", ok, &format!("{} {}", v["Browser"].as_str().unwrap_or("null"), ws));
        if v.get("webSocketDebuggerUrl").is_none() {
            return Err("KeyError: webSocketDebuggerUrl".into());
        }
        Ok(ws)
    }
    .await;
    match r {
        Ok(w) => browser_ws = w,
        Err(e) => {
            c.check("json/version", false, &e.to_string());
            return 1;
        }
    }

    // --- browser websocket answers CDP
    let r: R<()> = async {
        let mut ws = ws_connect(&browser_ws).await?;
        let r = rpc(&mut ws, 1, "Browser.getVersion", json!({})).await?;
        let prod = r["result"]["product"].as_str().unwrap_or("");
        c.check("browser websocket from /json/version answers Browser.getVersion", !prod.is_empty(), &trunc(&r["result"].to_string(), 80));
        Ok(())
    }
    .await;
    if let Err(e) = r {
        c.check("browser websocket from /json/version answers Browser.getVersion", false, &e.to_string());
    }

    // --- per-page websocket
    let r: R<()> = async {
        let list: Value = serde_json::from_str(&http("GET", port, "/json/list").await?.1)?;
        let page_ws = list[0]["webSocketDebuggerUrl"].as_str().ok_or("no page ws url")?.to_string();
        let mut ws = ws_connect(&page_ws).await?;
        let r = rpc(&mut ws, 1, "Runtime.evaluate", json!({"expression": "1+2", "returnByValue": true})).await?;
        c.check("page websocket evaluates without a sessionId", r["result"]["result"]["value"] == json!(3), &trunc(&r.to_string(), 100));
        Ok(())
    }
    .await;
    if let Err(e) = r {
        c.check("page websocket evaluates without a sessionId", false, &e.to_string());
    }

    // --- reconnect
    let r: R<()> = async {
        let mut ws = ws_connect(&browser_ws).await?;
        let r = rpc(&mut ws, 1, "Target.createTarget", json!({"url": "about:blank"})).await?;
        let tid = r["result"]["targetId"].as_str().ok_or("no targetId")?.to_string();
        let _ = ws.close(None).await;
        drop(ws);
        let mut ws2 = ws_connect(&browser_ws).await?;
        let r2 = rpc(&mut ws2, 1, "Target.getTargets", json!({})).await?;
        let ids: Vec<String> = r2["result"]["targetInfos"].as_array().ok_or("no targetInfos")?.iter().filter_map(|t| t["targetId"].as_str().map(String::from)).collect();
        c.check("reconnect: a page created by a closed connection is still there", ids.contains(&tid), &format!("{tid} in {} targets", ids.len()));
        let listed: Value = serde_json::from_str(&http("GET", port, "/json/list").await?.1)?;
        let has = listed.as_array().map_or(false, |a| a.iter().any(|t| t["id"].as_str() == Some(&tid)));
        c.check("reconnect: and /json/list agrees", has, "");
        Ok(())
    }
    .await;
    if let Err(e) = r {
        c.check("reconnect", false, &e.to_string());
    }

    // --- agent-browser (TestAgentBrowserCDPProxy)
    let home = std::env::temp_dir().join(format!("ab-home-{}-{port}", std::process::id()));
    let _ = std::fs::create_dir_all(&home);
    let abx = |args: Vec<String>, secs: u64| {
        let home = home.clone();
        let ab = ab.to_path_buf();
        async move {
            let mut cmd = Command::new(ab);
            cmd.args(&args).env("HOME", &home).env("AGENT_BROWSER_SOCKET_DIR", &home).env("NO_PROXY", "127.0.0.1,localhost").env("no_proxy", "127.0.0.1,localhost");
            for k in ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy", "ALL_PROXY", "all_proxy"] {
                cmd.env_remove(k);
            }
            cmd.stdin(Stdio::null()).kill_on_drop(true);
            let out = timeout(Duration::from_secs(secs), cmd.output()).await.map_err(|_| -> E { "timed out".into() })??;
            let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            Ok::<(i32, String), E>((out.status.code().unwrap_or(-1), text.trim().to_string()))
        }
    };
    let p = port.to_string();
    for (label, target) in [("--cdp <port>", p.clone()), ("--cdp http://127.0.0.1:<port>", base.clone())] {
        let name = format!("agent-browser {label} snapshot --json");
        match abx(vec!["--cdp".into(), target, "snapshot".into(), "--json".into()], 60).await {
            Ok((rc, out)) => c.check(&name, rc == 0 && (out.contains('{') || out.contains('[')), &format!("exit {rc}: {:?}", trunc(&out, 90))),
            Err(e) => c.check(&name, false, &e.to_string()),
        }
    }
    let r: R<()> = async {
        let (rc, out) = abx(vec!["--cdp".into(), p.clone(), "open".into(), fixture.into()], 60).await?;
        c.check("agent-browser open <url>", rc == 0, &format!("exit {rc}: {:?}", trunc(&out, 90)));
        let (rc, out) = abx(vec!["--cdp".into(), p.clone(), "get".into(), "url".into(), "--json".into()], 60).await?;
        c.check("agent-browser get url reflects the navigation", rc == 0 && out.contains("kernel-fixture"), &format!("exit {rc}: {:?}", trunc(&out, 90)));
        let (rc, out) = abx(vec!["--cdp".into(), p.clone(), "get".into(), "title".into(), "--json".into()], 60).await?;
        c.check("agent-browser get title", rc == 0 && out.contains("Example Domain"), &format!("exit {rc}: {:?}", trunc(&out, 90)));
        Ok(())
    }
    .await;
    if let Err(e) = r {
        c.check("agent-browser open/get", false, &e.to_string());
    }
    let _ = abx(vec!["--cdp".into(), p.clone(), "close".into()], 20).await;
    let _ = std::fs::remove_dir_all(&home);
    println!("   ({} checks, {} failed)", c.total, c.fails);
    c.fails
}

async fn serve_fixture(l: TcpListener) {
    loop {
        let Ok((mut s, _)) = l.accept().await else { continue };
        tokio::spawn(async move {
            let mut buf = vec![0u8; 4096];
            let n = s.read(&mut buf).await.unwrap_or(0);
            let head = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = head.split_whitespace().nth(1).unwrap_or("/");
            let r = if path.starts_with("/kernel-fixture.html") {
                format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{FIXTURE_HTML}", FIXTURE_HTML.len())
            } else {
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
            };
            let _ = s.write_all(r.as_bytes()).await;
            let _ = s.shutdown().await;
        });
    }
}

async fn up(port: u16) -> bool {
    for _ in 0..50 {
        if http("GET", port, "/json/version").await.is_ok() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    false
}

fn env_path(var: &str, default: PathBuf) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or(default)
}

#[tokio::main]
async fn main() {
    let lex = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lexbench");
    let ab = env_path("AGENT_BROWSER_BIN", lex.join("node_modules/.bin/agent-browser"));
    let chrome = env_path("CHROME_BIN", lex.join("build_artifacts/chrome-for-testing/bin/chrome"));
    let webfold = env_path("WEBFOLD_BIN", lex.join("build_artifacts/webfold/bin/webfold"));
    let mut flavors: Vec<String> = std::env::args().skip(1).collect();
    if flavors.is_empty() {
        flavors = vec!["webfold".into(), "chrome".into()];
    }

    let work = std::env::temp_dir().join(format!("kernel-contract-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&work);
    let l = TcpListener::bind("127.0.0.1:0").await.expect("bind fixture");
    let fport = l.local_addr().unwrap().port();
    tokio::spawn(serve_fixture(l));
    let fixture = format!("http://127.0.0.1:{fport}/kernel-fixture.html");

    let mut rc = 0;
    for (i, flavor) in flavors.iter().enumerate() {
        let port = 9600 + ((std::process::id() as u16).wrapping_add(i as u16 * 37) % 200);
        let mut cmd;
        match flavor.as_str() {
            "webfold" => {
                cmd = Command::new(&webfold);
                cmd.args(["headless", "serve", &port.to_string()]);
            }
            "chrome" => {
                cmd = Command::new(&chrome);
                cmd.env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/bus").args([
                    "--headless=new".to_string(),
                    "--no-sandbox".into(),
                    "--disable-gpu".into(),
                    format!("--user-data-dir={}", work.join("chrome-profile").display()),
                    format!("--remote-debugging-port={port}"),
                    "about:blank".into(),
                ]);
            }
            other => {
                eprintln!("unknown flavor {other} (webfold|chrome)");
                std::process::exit(2);
            }
        }
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
        let mut child: Child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                println!("== {flavor} ==\nFAIL start {flavor} -- {e}");
                rc = 1;
                continue;
            }
        };
        up(port).await; // like run.sh, proceed either way: a dead engine fails the checks below
        println!("== {flavor} ==");
        if contract(port, &fixture, &ab).await > 0 {
            rc = 1;
        }
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
    let _ = std::fs::remove_dir_all(&work);
    std::process::exit(rc);
}
