//! Live accessibility audit over CDP, scored against seeded defects.
//!
//! Rust port of bench/tests/a11y-live/run.py. Checks (standard CDP commands only, so the same code runs on Chrome and webfold):
//!   2.1.2 keyboard trap / 2.1.1 unreachable   press Tab through the page and record document.activeElement
//!   2.4.7 focus visible                       screenshot an element's neighbourhood focused and not focused
//!   2.1.1 mouse-only control                  DOMDebugger click listeners on an element that cannot take focus
//!   4.1.2 name, role, value                   Accessibility.getFullAXTree: interactive node with an empty name
//!   2.5.8 target size                         getBoundingClientRect of every tab stop under 24x24 CSS px
//!
//!   CHROME_BIN=... WEBFOLD_BIN=... a11y-live [--json out.json] [--caretaker out.json] [--fixtures DIR]
mod cdp;
mod journey;

use cdp::*;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::time::sleep;

const TABBABLE: &str = r#"(function(){
  var out=[]; var all=document.querySelectorAll('a[href],button,input,select,textarea,[tabindex]');
  for (var i=0;i<all.length;i++){var e=all[i];
    if (e.disabled || (e.type==='hidden') || (e.tabIndex<0)) continue;
    var r=e.getBoundingClientRect(); if (r.width===0 && r.height===0) continue;
    out.push(e.id||('#'+i));}
  return out;})()"#;
const ACTIVE: &str = "document.activeElement && document.activeElement !== document.body ? (document.activeElement.id || document.activeElement.tagName) : ''";
const RECT: &str = "(function(id){var r=document.getElementById(id).getBoundingClientRect();return {x:r.left+scrollX,y:r.top+scrollY,w:r.width,h:r.height}})";
const BLUR: &str = "document.activeElement && document.activeElement.blur && document.activeElement.blur()";
const INTERACTIVE: [&str; 9] = ["button", "textbox", "link", "checkbox", "radio", "combobox", "searchbox", "switch", "slider"];

struct Page<'a> {
    c: &'a mut Cdp,
    s: String,
}

impl Page<'_> {
    async fn ev(&mut self, expr: &str) -> Value {
        let p = json!({"expression": expr, "returnByValue": true, "awaitPromise": true});
        match self.c.call("Runtime.evaluate", p, Some(&self.s)).await {
            Ok(r) => r["result"]["result"]["value"].clone(),
            Err(_) => Value::Null,
        }
    }
    async fn tab(&mut self) {
        for typ in ["keyDown", "keyUp"] {
            let p = json!({"type": typ, "key": "Tab", "code": "Tab", "windowsVirtualKeyCode": 9, "modifiers": 0});
            let _ = self.c.call("Input.dispatchKeyEvent", p, Some(&self.s)).await;
        }
    }
    async fn shot(&mut self, r: &Value) -> String {
        let pad = 8.0;
        let f = |k: &str| r[k].as_f64().unwrap_or(0.0);
        let clip = json!({"x": (f("x") - pad).max(0.0), "y": (f("y") - pad).max(0.0), "width": f("w") + 2.0 * pad, "height": f("h") + 2.0 * pad, "scale": 1});
        match self.c.call("Page.captureScreenshot", json!({"format": "png", "clip": clip}), Some(&self.s)).await {
            Ok(r) => r["result"]["data"].as_str().unwrap_or("").to_string(),
            Err(_) => String::new(),
        }
    }
}

fn finding(rule: &str, sc: &str, level: &str, selector: &str, message: String, severity: &str) -> Value {
    json!({"rule": rule, "sc": sc, "level": level, "severity": severity, "confidence": "deterministic", "selector": format!("#{selector}"), "message": message})
}

/// Run every live check on `url`; returns caretaker-shaped findings.
async fn audit(page: &mut Page<'_>, url: &str) -> Res<Vec<Value>> {
    let s = page.s.clone();
    page.c.call("Page.navigate", json!({"url": url}), Some(&s)).await?;
    sleep(Duration::from_millis(400)).await;
    let mut out = vec![];
    let tabbable: Vec<String> = page.ev(TABBABLE).await.as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();

    // keyboard: Tab through, record the stops
    page.ev(BLUR).await;
    let mut stops: Vec<String> = vec![];
    for _ in 0..(3 * tabbable.len() + 3) {
        page.tab().await;
        stops.push(page.ev(ACTIVE).await.as_str().unwrap_or("").to_string());
    }
    let reached: BTreeSet<&String> = stops.iter().filter(|s| !s.is_empty()).collect();
    let unreached: Vec<&String> = tabbable.iter().filter(|t| !reached.contains(t)).collect();
    if !tabbable.is_empty() && !unreached.is_empty() {
        // a cycle is a trap when it excludes a tabbable element and never leaves a small set
        let tail_len = (2 * tabbable.len() + 1).min(stops.len());
        let cycle: BTreeSet<&String> = stops[stops.len() - tail_len..].iter().filter(|s| !s.is_empty()).collect();
        let trapped: Vec<&String> = cycle.into_iter().filter(|s| tabbable.contains(s)).collect();
        let last4: BTreeSet<&String> = stops[stops.len().saturating_sub(4)..].iter().collect();
        if !trapped.is_empty() && last4.len() <= 2 && trapped.len() <= 2 {
            let names = |v: &[&String]| v.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ");
            for sel in &trapped {
                let verb = if unreached.len() == 1 { "is" } else { "are" };
                out.push(finding("no-keyboard-trap", "2.1.2", "A", sel, format!("Tab never leaves {}; {} {verb} never reached.", names(&trapped), names(&unreached)), "serious"));
            }
        }
        for sel in &unreached {
            out.push(finding("keyboard-unreachable", "2.1.1", "A", sel, "Not reached by pressing Tab through the page.".into(), "serious"));
        }
    }

    // focus visible: pixels around the element change when it takes focus
    for sel in &tabbable {
        if sel.starts_with('#') {
            continue;
        }
        let q = serde_json::to_string(sel)?;
        let rect = page.ev(&format!("({RECT})({q})")).await;
        let (w, h) = (rect["w"].as_f64().unwrap_or(0.0), rect["h"].as_f64().unwrap_or(0.0));
        if rect.is_null() || w <= 0.0 {
            continue;
        }
        page.ev(BLUR).await;
        let before = page.shot(&rect).await;
        page.ev(&format!("document.getElementById({q}).focus()")).await;
        let after = page.shot(&rect).await;
        page.ev(BLUR).await;
        if !before.is_empty() && !after.is_empty() && before == after {
            out.push(finding("focus-visible", "2.4.7", "AA", sel, "Focusing this control changes no pixel around it: there is no visible focus indicator.".into(), "serious"));
        }
        if w < 24.0 || h < 24.0 {
            out.push(finding("target-size-minimum", "2.5.8", "AA", sel, format!("Target is {w:.0}x{h:.0} CSS px, under 24x24."), "moderate"));
        }
    }

    // mouse-only: a click listener on something Tab cannot reach
    let ids: Vec<String> = page.ev("Array.prototype.map.call(document.querySelectorAll('[id]'),function(e){return e.id})").await.as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
    for id in ids {
        if tabbable.contains(&id) {
            continue;
        }
        let q = serde_json::to_string(&id)?;
        let obj = page.c.call("Runtime.evaluate", json!({"expression": format!("document.getElementById({q})")}), Some(&s)).await?;
        let Some(oid) = obj["result"]["result"]["objectId"].as_str() else { continue };
        let ls = page.c.call("DOMDebugger.getEventListeners", json!({"objectId": oid}), Some(&s)).await?;
        let clicky = ls["result"]["listeners"].as_array().map(|a| a.iter().any(|l| ["click", "mousedown", "mouseup", "pointerdown"].contains(&l["type"].as_str().unwrap_or("")))).unwrap_or(false);
        if clicky {
            let tag = page.ev(&format!("document.getElementById({q}).tagName.toLowerCase()")).await;
            if !["a", "button", "input", "select", "textarea", "summary"].contains(&tag.as_str().unwrap_or("")) {
                out.push(finding("keyboard", "2.1.1", "A", &id, "Has a mouse click listener but cannot take keyboard focus: operable by mouse only.".into(), "serious"));
            }
        }
    }

    // name, role, value from the accessibility tree
    let tree = page.c.call("Accessibility.getFullAXTree", json!({}), Some(&s)).await?;
    for n in tree["result"]["nodes"].as_array().cloned().unwrap_or_default() {
        let role = n["role"]["value"].as_str().unwrap_or("");
        let name = n["name"]["value"].as_str().unwrap_or("").trim();
        if n["ignored"].as_bool().unwrap_or(false) || !INTERACTIVE.contains(&role) || !name.is_empty() {
            continue;
        }
        let Some(b) = n.get("backendDOMNodeId").filter(|v| !v.is_null()) else { continue };
        let d = page.c.call("DOM.describeNode", json!({"backendNodeId": b}), Some(&s)).await?;
        let attrs = d["result"]["node"]["attributes"].as_array().cloned().unwrap_or_default();
        let id = attrs.chunks(2).find(|c| c[0] == "id").and_then(|c| c.get(1)).and_then(|v| v.as_str()).unwrap_or("");
        if !id.is_empty() {
            out.push(finding("name-role-value", "4.1.2", "A", id, format!("{role} has no accessible name."), "critical"));
        }
    }
    Ok(out)
}

/// The id in a selector like "main > #foo" (the trailing #id, else the first one).
fn selector_id(sel: &str) -> String {
    fn grab(s: &str) -> String {
        s.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '-').collect()
    }
    let t = sel.trim_end();
    if let Some(i) = t.rfind('#') {
        let g = grab(&t[i + 1..]);
        if !g.is_empty() && i + 1 + g.len() == t.len() {
            return g;
        }
    }
    sel.find('#').map(|i| grab(&sel[i + 1..])).unwrap_or_default()
}

/// webfold's own static rule engine over the same page, for comparison.
async fn static_audit(page: &mut Page<'_>, url: &str) -> Res<Vec<Value>> {
    let s = page.s.clone();
    page.c.call("Page.navigate", json!({"url": url}), Some(&s)).await?;
    sleep(Duration::from_millis(400)).await;
    let r = page.c.call("webfold.auditAccessibility", json!({}), Some(&s)).await?;
    Ok(r["result"]["findings"].as_array().cloned().unwrap_or_default().iter().map(|f| {
        json!({"rule": f["rule"], "sc": f["sc"], "level": f["level"], "severity": f["severity"], "confidence": f["confidence"],
               "selector": format!("#{}", selector_id(f["selector"].as_str().unwrap_or(""))), "message": f["message"]})
    }).collect())
}

type Key = (String, String);
fn key(f: &Value) -> Key {
    (f["sc"].as_str().unwrap_or("").to_string(), f["selector"].as_str().unwrap_or("").trim_start_matches('#').to_string())
}

fn seeded(expected: &Value, fx: &str) -> BTreeSet<Key> {
    let mut out = BTreeSet::new();
    for (sc, ids) in expected[fx].as_object().into_iter().flatten() {
        for i in ids.as_array().into_iter().flatten() {
            out.insert((sc.split('-').next().unwrap().to_string(), i.as_str().unwrap().to_string()));
        }
    }
    out
}

/// Serve `dir` over HTTP on an ephemeral port (fixtures only: no directory traversal).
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
                let ct = if path.ends_with(".json") { "application/json" } else { "text/html; charset=utf-8" };
                let head = format!("HTTP/1.0 {status}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\n\r\n", body.len());
                let _ = s.write_all(head.as_bytes()).await;
                let _ = s.write_all(&body).await;
            });
        }
    });
    port
}

async fn run_engine(cmd: Vec<String>, port: u16, base: &str, fixtures: &[String], is_webfold: bool) -> Res<Vec<(String, BTreeMap<String, Vec<Value>>)>> {
    let eng = Engine::spawn(&cmd, port)?;
    let res = async {
        let mut c = Cdp::connect(&eng.ws_url().await?).await?;
        let s = c.new_page().await?;
        for d in ["Page", "Runtime", "DOM", "Accessibility"] {
            c.call(&format!("{d}.enable"), json!({}), Some(&s)).await?;
        }
        let mut page = Page { c: &mut c, s };
        let mut live = BTreeMap::new();
        for fx in fixtures {
            live.insert(fx.clone(), audit(&mut page, &format!("{base}/{fx}.html")).await?);
        }
        let mut out = vec![("live".to_string(), live)];
        if is_webfold {
            let mut all = BTreeMap::new();
            for fx in fixtures {
                all.insert(fx.clone(), static_audit(&mut page, &format!("{base}/{fx}.html")).await?);
            }
            let det = all.iter().map(|(k, v)| (k.clone(), v.iter().filter(|f| f["confidence"] == "deterministic").cloned().collect())).collect();
            out.push(("static (all)".into(), all));
            out.push(("static (deterministic only)".into(), det));
        }
        Ok(out)
    }.await;
    eng.stop().await;
    res
}

#[tokio::main]
async fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opt = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let fixtures_dir = opt("--fixtures").map(PathBuf::from).unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures"));
    if let Some(p) = opt("--journey-json") {
        let base = format!("http://127.0.0.1:{}", serve(fixtures_dir.clone()).await);
        return journey::execute(&base, Path::new(&p)).await;
    }
    let expected: Value = serde_json::from_slice(&std::fs::read(fixtures_dir.join("expected.json"))?)?;
    let fixtures: Vec<String> = expected.as_object().unwrap().keys().cloned().collect();
    let base = format!("http://127.0.0.1:{}", serve(fixtures_dir.clone()).await);

    // results: label -> fixture -> findings (labels as in the Python lane's out.json)
    let mut results: Vec<(String, BTreeMap<String, Vec<Value>>)> = vec![];
    if let Ok(bin) = std::env::var("CHROME_BIN") {
        let port = free_port();
        let tmp = std::env::temp_dir().join(format!("a11y-live-chrome-{port}"));
        let cmd = vec![bin, "--headless=new".into(), "--no-sandbox".into(), "--disable-gpu".into(), format!("--remote-debugging-port={port}"), format!("--user-data-dir={}", tmp.display()), "about:blank".into()];
        for (_, v) in run_engine(cmd, port, &base, &fixtures, false).await? {
            results.push(("chrome".into(), v));
        }
        let _ = std::fs::remove_dir_all(tmp);
    }
    if let Ok(bin) = std::env::var("WEBFOLD_BIN") {
        let port = free_port();
        let cmd = vec![bin, "headless".into(), "serve".into(), port.to_string()];
        for (label, v) in run_engine(cmd, port, &base, &fixtures, true).await? {
            results.push((if label == "live" { "webfold".into() } else { format!("webfold {label}") }, v));
        }
    }

    println!("| engine | fixture | seeded | found | seeded found | outside the seeded list | missed |");
    println!("|---|---|---:|---:|---:|---:|---:|");
    let mut totals = vec![];
    for (name, per) in &results {
        let (mut tp, mut fp, mut fn_) = (0, 0, 0);
        for fx in &fixtures {
            let want = seeded(&expected, fx);
            let got: BTreeSet<Key> = per[fx].iter().map(key).collect();
            let (a, b, c) = (want.intersection(&got).count(), got.difference(&want).count(), want.difference(&got).count());
            tp += a; fp += b; fn_ += c;
            let note = if b > 0 || c > 0 { format!("  <!-- fp={:?} missed={:?} -->", got.difference(&want).collect::<Vec<_>>(), want.difference(&got).collect::<Vec<_>>()) } else { String::new() };
            println!("| {name} | {fx} | {} | {} | {a} | {b} | {c} |{note}", want.len(), got.len());
        }
        totals.push((name.clone(), tp, fp, fn_));
    }
    println!();
    for (name, tp, fp, fn_) in &totals {
        let p = if tp + fp > 0 { *tp as f64 / (tp + fp) as f64 } else { 1.0 };
        let r = if tp + fn_ > 0 { *tp as f64 / (tp + fn_) as f64 } else { 1.0 };
        println!("{name}: precision {p:.2}, recall {r:.2} (tp {tp}, fp {fp}, missed {fn_}), seeded defects found {tp} of {}", tp + fn_);
    }
    let get = |n: &str| results.iter().find(|(k, _)| k == n).map(|(_, v)| v);
    if let (Some(a), Some(b)) = (get("chrome"), get("webfold")) {
        let agree = fixtures.iter().filter(|fx| a[*fx].iter().map(key).collect::<BTreeSet<_>>() == b[*fx].iter().map(key).collect::<BTreeSet<_>>()).count();
        println!("engines agree exactly on {agree} of {} fixtures", fixtures.len());
    }
    let as_json = |v: &BTreeMap<String, Vec<Value>>| Value::Object(v.iter().map(|(k, f)| (k.clone(), Value::Array(f.clone()))).collect::<Map<_, _>>());
    if let Some(p) = opt("--json") {
        let m: Map<String, Value> = results.iter().map(|(k, v)| (k.clone(), as_json(v))).collect();
        std::fs::write(p, serde_json::to_string_pretty(&Value::Object(m))?)?;
    }
    if let Some(p) = opt("--caretaker") {
        let (engine, per) = results.iter().find(|(k, _)| k == "webfold").or(results.first()).map(|(k, v)| (k.clone(), v)).ok_or("no engine ran")?;
        let findings: Vec<Value> = per.iter().flat_map(|(fx, fs)| fs.iter().map(move |f| { let mut f = f.clone(); f["target"] = json!(fx); f })).collect();
        let env = json!({"schema": "caretaker.qa-report", "schema_version": "1.0", "producer": "webfold-a11y-live", "producer_version": "0.1.0",
            "targets": [], "visual": [], "a11y": findings, "security": [],
            "warnings": [format!("findings come from {engine} running the live checks on {} fixtures", per.len())]});
        std::fs::write(p, serde_json::to_string_pretty(&env)?)?;
    }
    Ok(())
}

