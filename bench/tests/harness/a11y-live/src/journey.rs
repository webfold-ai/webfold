//! Use the existing Rust CDP runner and the same synthetic reference journey.
use crate::cdp::*;
use serde_json::{json, Value};
use std::{
    io::Write,
    path::Path,
    time::{Duration, Instant},
};
use tokio::time::{sleep, timeout};

const CHECKS: [&str; 5] = [
    "keyboard-reaches-skip",
    "keyboard-reaches-opener",
    "keyboard-opens-dialog-and-focuses-input",
    "escape-restores-focus-and-announces",
    "no-horizontal-overflow",
];

async fn call(c: &mut Cdp, s: &str, method: &str, params: Value) -> Res<Value> {
    let v = timeout(
        Duration::from_secs(4),
        c.call_t(method, params, Some(s), 3.5),
    )
    .await??;
    if !v["error"].is_null() || !v.get("result").is_some() {
        return Err("unsupported or failed CDP command".into());
    }
    Ok(v)
}
async fn eval(c: &mut Cdp, s: &str, expr: &str) -> Res<Value> {
    let v = call(
        c,
        s,
        "Runtime.evaluate",
        json!({"expression":expr,"returnByValue":true,"awaitPromise":true}),
    )
    .await?;
    if !v["result"]["exceptionDetails"].is_null() {
        return Err("fixture evaluation failed".into());
    }
    v["result"]["result"]
        .get("value")
        .cloned()
        .ok_or_else(|| "no evaluated value".into())
}
async fn key(c: &mut Cdp, s: &str, key: &str, code: &str, n: u32) -> Res<()> {
    for t in ["keyDown", "keyUp"] {
        call(c,s,"Input.dispatchKeyEvent",json!({"type":t,"key":key,"code":code,"windowsVirtualKeyCode":n,"nativeVirtualKeyCode":n})).await?;
    }
    Ok(())
}
fn record(width: u32, id: &str, state: &str, start: Instant) -> Value {
    json!({"width":width,"id":id,"state":state,"elapsed_ms":start.elapsed().as_millis() as u64})
}
fn result(width: u32, id: &str, r: Res<bool>, start: Instant) -> Value {
    record(
        width,
        id,
        match r {
            Ok(true) => "passed",
            Ok(false) => "failed",
            Err(_) => "not_measured",
        },
        start,
    )
}
async fn wait_true(c: &mut Cdp, s: &str, expr: &str) -> Res<bool> {
    let end = Instant::now() + Duration::from_secs(3);
    loop {
        if eval(c, s, expr).await? == true {
            return Ok(true);
        }
        if Instant::now() >= end {
            return Ok(false);
        }
        sleep(Duration::from_millis(40)).await;
    }
}
async fn checks(c: &mut Cdp, s: &str, base: &str, width: u32) -> Res<Vec<Value>> {
    call(c, s, "Page.enable", json!({})).await?;
    call(c, s, "Runtime.enable", json!({})).await?;
    call(
        c,
        s,
        "Emulation.setDeviceMetricsOverride",
        json!({"width":width,"height":800,"deviceScaleFactor":1,"mobile":false}),
    )
    .await?;
    let u = format!("{base}/journey.html");
    let nav = call(c, s, "Page.navigate", json!({"url":u})).await?;
    if !nav["result"]["errorText"].is_null() {
        return Err("navigation failed".into());
    }
    if !wait_true(
        c,
        s,
        "document.readyState === 'complete' && !!document.getElementById('skip')",
    )
    .await?
        || eval(c, s, "innerWidth").await? != width
        || eval(c, s, "location.href").await? != u
    {
        return Err("viewport or fixture not observed".into());
    }
    let mut rows = vec![];
    let t = Instant::now();
    let r = async {
        key(c, s, "Tab", "Tab", 9).await?;
        Ok(eval(c, s, "document.activeElement.id").await? == "skip")
    }
    .await;
    rows.push(result(width, CHECKS[0], r, t));
    let t = Instant::now();
    let r = async {
        eval(c, s, "(document.getElementById('skip').focus(), true)").await?;
        key(c, s, "Tab", "Tab", 9).await?;
        Ok(eval(c, s, "document.activeElement.id").await? == "open")
    }
    .await;
    rows.push(result(width, CHECKS[1], r, t));
    let t = Instant::now();
    let r = async {
        eval(c, s, "(document.getElementById('open').focus(), true)").await?;
        key(c, s, "Enter", "Enter", 13).await?;
        Ok(eval(
            c,
            s,
            "document.activeElement.id === 'name' && document.getElementById('modal').open",
        )
        .await?
            == true)
    }
    .await;
    let opened = matches!(r, Ok(true));
    rows.push(result(width, CHECKS[2], r, t));
    let t = Instant::now();
    if opened {
        let r=async{key(c,s,"Escape","Escape",27).await?;wait_true(c,s,"!document.getElementById('modal').open && document.activeElement.id === 'open' && document.getElementById('status').textContent === 'Closed'").await}.await;
        rows.push(result(width, CHECKS[3], r, t));
    } else {
        rows.push(record(width, CHECKS[3], "not_measured", t));
    }
    let t = Instant::now();
    let r = eval(c, s, "document.documentElement.scrollWidth <= innerWidth")
        .await
        .map(|v| v == true);
    rows.push(result(width, CHECKS[4], r, t));
    Ok(rows)
}
pub async fn execute(base: &str, output: &Path) -> Res<()> {
    // Only binaries explicit in the existing harness environment; no remote CDP endpoint.
    let mut engines = serde_json::Map::new();
    for (env, label) in [
        ("CHROME_BIN", "chromium-reference"),
        ("WEBFOLD_BIN", "webfold-cdp"),
    ] {
        let Ok(bin) = std::env::var(env) else {
            continue;
        };
        let port = free_port();
        let tmp = std::env::temp_dir().join(format!("a11y-journey-chrome-{port}"));
        let cmd = if env == "CHROME_BIN" {
            vec![
                bin,
                "--headless=new".into(),
                "--no-sandbox".into(),
                "--disable-gpu".into(),
                format!("--remote-debugging-port={port}"),
                format!("--user-data-dir={}", tmp.display()),
                "about:blank".into(),
            ]
        } else {
            vec![bin, "headless".into(), "serve".into(), port.to_string()]
        };
        let engine = Engine::spawn(&cmd, port)?;
        let measured = timeout(Duration::from_secs(90), async {
            let mut c = Cdp::connect(&engine.ws_url().await?).await?;
            let mut rows = vec![];
            for width in [320, 1350] {
                let t = Instant::now();
                let observations = match c.new_page().await {
                    Ok(s) => checks(&mut c, &s, base, width).await,
                    Err(e) => Err(e),
                };
                match observations {
                    Ok(records) => rows.extend(records),
                    Err(_) => {
                        rows.extend(CHECKS.iter().map(|id| record(width, id, "not_measured", t)))
                    }
                }
            }
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(rows)
        })
        .await;
        engine.stop().await;
        if env == "CHROME_BIN" {
            let _ = std::fs::remove_dir_all(tmp);
        }
        let rows = match measured {
            Ok(Ok(rows)) => rows,
            _ => [320, 1350]
                .iter()
                .flat_map(|w| {
                    CHECKS
                        .iter()
                        .map(move |id| record(*w, id, "not_measured", Instant::now()))
                })
                .collect(),
        };
        engines.insert(label.into(),json!({"passed":rows.iter().filter(|x|x["state"]=="passed").count(),"failed":rows.iter().filter(|x|x["state"]=="failed").count(),"not_measured":rows.iter().filter(|x|x["state"]=="not_measured").count(),"total":rows.len(),"results":rows}));
    }
    if engines.is_empty() {
        return Err("set WEBFOLD_BIN or CHROME_BIN".into());
    }
    let result = json!({"fixture":"synthetic local keyboard/dialog/reflow","wcag_conformance":"not_assessed","engines":engines});
    let mut f = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(output)?;
    writeln!(f, "{}", serde_json::to_string_pretty(&result)?)?;
    f.sync_all()?;
    Ok(())
}
