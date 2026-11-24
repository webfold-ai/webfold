//! JavaScript expression parity: ordinary page-script expressions evaluated over raw CDP (`Runtime.evaluate`) on each engine,
//! each engine's answer compared with Chrome's. Rust port of bench/tests/js-expr-parity/{run.sh,run.mjs}; the expressions stay in exprs.json.
//!
//! The engines' own CDP batteries evaluate `1+2` and DOM reads the CDP layer answers natively; real clients (wait_for_function,
//! evaluate with code) send general JavaScript. This counts how much of it each engine gets the same answer to as Chrome.
//!
//!   js-expr-parity [--json out.json] [--diff] [--page page.html] [--exprs exprs.json] [name=PORT|name=http://127.0.0.1:PORT ...]
//!
//! With no `name=...` endpoints it starts the engines named by CHROME_BIN, WEBFOLD_BIN, MOLI_BIN and LIGHTPANDA_BIN (each optional,
//! but Chrome is the reference and is required).
mod cdp;

use cdp::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::time::sleep;

/// Serve `dir` over HTTP on an ephemeral port (flat files only: no directory traversal).
async fn serve(dir: PathBuf) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = l.accept().await else { continue };
            let dir = dir.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").split('?').next().unwrap().trim_start_matches('/').to_string();
                let body = if path.contains("..") || path.contains('/') { None } else { tokio::fs::read(dir.join(&path)).await.ok() };
                let (status, body) = match body {
                    Some(b) => ("200 OK", b),
                    None => ("404 Not Found", b"not found".to_vec()),
                };
                let head = format!("HTTP/1.0 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\r\n", body.len());
                let _ = s.write_all(head.as_bytes()).await;
                let _ = s.write_all(&body).await;
            });
        }
    });
    port
}

/// `JSON.stringify` of a value that came back from the page, as JavaScript would print it (integral floats lose the ".0").
fn js_stringify(v: &Value) -> String {
    match v {
        Value::Number(n) => match n.as_f64() {
            Some(f) if n.is_f64() && f.fract() == 0.0 && f.abs() < 1e21 => format!("{}", f as i128),
            _ => n.to_string(),
        },
        Value::Array(a) => format!("[{}]", a.iter().map(js_stringify).collect::<Vec<_>>().join(",")),
        Value::Object(o) => format!("{{{}}}", o.iter().map(|(k, v)| format!("{}:{}", Value::String(k.clone()), js_stringify(v))).collect::<Vec<_>>().join(",")),
        other => other.to_string(),
    }
}

/// What `JSON.stringify(result === undefined ? '__undefined__' : result)` yields for a Runtime.evaluate reply, or `ERR:...`.
fn render(reply: &Value) -> String {
    if let Some(e) = reply.get("error") {
        return format!("ERR:{}", first_line(e["message"].as_str().unwrap_or("protocol error")));
    }
    let r = &reply["result"];
    if let Some(ex) = r.get("exceptionDetails") {
        let msg = ex["exception"]["description"].as_str().or(ex["exception"]["value"].as_str()).or(ex["text"].as_str()).unwrap_or("exception");
        return format!("ERR:{}", first_line(msg));
    }
    let o = &r["result"];
    if let Some(v) = o.get("value") {
        return js_stringify(v);
    }
    if let Some(u) = o["unserializableValue"].as_str() {
        // NaN and +-Infinity stringify to null, -0 to 0; a BigInt makes JSON.stringify throw
        return match u {
            "NaN" | "Infinity" | "-Infinity" => "null".into(),
            "-0" => "0".into(),
            _ => "ERR:Do not know how to serialize a BigInt".into(),
        };
    }
    match o["type"].as_str() {
        Some("undefined") => "\"__undefined__\"".into(),
        Some("object") if o["subtype"] == "null" => "null".into(),
        t => format!("ERR:no value in reply (type {})", t.unwrap_or("?")),
    }
}

fn first_line(s: &str) -> String {
    s.lines().next().unwrap_or("").chars().take(70).collect()
}

async fn collect(port: u16, page_url: &str, exprs: &[String]) -> Res<Vec<String>> {
    let mut c = Cdp::connect(&Engine::ws_url_for(port).await?).await?;
    let s = c.new_page().await?;
    let _ = c.call_t("Page.enable", json!({}), Some(&s), 5.0).await;
    let _ = c.call_t("Page.navigate", json!({"url": page_url}), Some(&s), 15.0).await;
    // wait for the load: the new document, readyState complete (tolerated like page.goto(...).catch in the original)
    for _ in 0..200 {
        let ok = c.call_t("Runtime.evaluate", json!({"expression": "location.href + ' ' + document.readyState", "returnByValue": true}), Some(&s), 5.0).await
            .map(|r| r["result"]["result"]["value"].as_str().map(|v| v.starts_with(page_url) && v.ends_with("complete")).unwrap_or(false)).unwrap_or(false);
        if ok { break; }
        sleep(Duration::from_millis(50)).await;
    }
    let mut out = vec![];
    for e in exprs {
        let p = json!({"expression": e, "returnByValue": true, "awaitPromise": true, "userGesture": true});
        out.push(match c.call_t("Runtime.evaluate", p, Some(&s), 4.0).await {
            Ok(r) => render(&r),
            Err(err) => format!("ERR:{}", first_line(&err.to_string())),
        });
    }
    Ok(out)
}

fn port_of(spec: &str) -> Option<u16> {
    spec.rsplit(':').next()?.trim_end_matches('/').parse().ok()
}

#[tokio::main]
async fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opt = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let exprs_path = opt("--exprs").map(PathBuf::from).unwrap_or_else(|| here.join("exprs.json"));
    let exprs: Vec<String> = serde_json::from_slice::<Vec<String>>(&std::fs::read(&exprs_path)?)?;
    let page = opt("--page").unwrap_or_else(|| "page.html".into());
    let page_url = if page.starts_with("http") { page } else { format!("http://127.0.0.1:{}/{page}", serve(here.join("pages")).await) };

    let mut engines: Vec<(String, u16)> = vec![];
    let mut spawned = vec![];
    let mut skip_next = false;
    for a in &args {
        if skip_next { skip_next = false; continue; }
        if ["--json", "--page", "--exprs"].contains(&a.as_str()) { skip_next = true; continue; }
        if let Some((n, u)) = a.split_once('=').filter(|_| !a.starts_with("--")) {
            engines.push((n.to_string(), port_of(u).ok_or("bad endpoint")?));
        }
    }
    if engines.is_empty() {
        let tmp = std::env::temp_dir().join(format!("js-expr-parity-{}", std::process::id()));
        let table: [(&str, &str, fn(u16, &Path) -> Vec<String>); 4] = [
            ("chrome", "CHROME_BIN", |p, t| vec!["--headless=new".into(), "--no-sandbox".into(), "--disable-gpu".into(), format!("--user-data-dir={}", t.display()), format!("--remote-debugging-port={p}"), "about:blank".into()]),
            ("webfold", "WEBFOLD_BIN", |p, _| vec!["headless".into(), "serve".into(), p.to_string()]),
            ("moli", "MOLI_BIN", |p, _| vec!["serve".into(), "--host".into(), "127.0.0.1".into(), "--port".into(), p.to_string()]),
            ("lightpanda", "LIGHTPANDA_BIN", |p, _| vec!["serve".into(), "--host".into(), "127.0.0.1".into(), "--port".into(), p.to_string()]),
        ];
        for (name, var, argv) in table {
            if let Ok(bin) = std::env::var(var) {
                let port = free_port();
                let mut cmd = vec![bin];
                cmd.extend(argv(port, &tmp.join(name)));
                spawned.push(Engine::spawn_env(&cmd, port, &[("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/bus")])?);
                engines.push((name.to_string(), port));
            }
        }
    }
    let mut out: Vec<(String, Vec<String>)> = vec![];
    for (name, port) in &engines {
        let rs = match collect(*port, &page_url, &exprs).await {
            Ok(r) => r,
            Err(e) => { eprintln!("{name}: {e}"); vec!["ERR:connect".to_string(); exprs.len()] }
        };
        out.push((name.clone(), rs));
    }
    for e in spawned { e.stop().await; }

    let Some((_, reference)) = out.iter().find(|(n, _)| n == "chrome") else {
        eprintln!("need a chrome=... reference");
        std::process::exit(2);
    };
    println!("expressions: {}   (match = same JSON value as Chrome)", exprs.len());
    for (name, rs) in &out {
        let ok = rs.iter().zip(reference).filter(|(a, b)| a == b).count();
        println!("  {name:<12} {ok:>3}/{}  {:.1}%", exprs.len(), 100.0 * ok as f64 / exprs.len() as f64);
    }
    if args.iter().any(|a| a == "--diff") {
        for (name, rs) in out.iter().filter(|(n, _)| n != "chrome") {
            println!("\n{name} differs on:");
            for ((e, a), b) in exprs.iter().zip(rs).zip(reference) {
                if a != b { println!("  {e}\n      chrome: {b}\n      {name}: {a}"); }
            }
        }
    }
    if let Some(p) = opt("--json") {
        let results: serde_json::Map<String, Value> = out.iter().map(|(n, rs)| (n.clone(), Value::Object(exprs.iter().zip(rs).map(|(e, r)| (e.clone(), json!(r))).collect()))).collect();
        std::fs::write(p, serde_json::to_string_pretty(&json!({"expressions": exprs, "results": results}))?)?;
    }
    Ok(())
}
