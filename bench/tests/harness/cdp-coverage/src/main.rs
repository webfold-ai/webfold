//! Two probes of webfold's CDP server against Chrome's own protocol description (Rust port of probe.py and platform_probe.py).
//!
//!   cdp-coverage commands [protocol.json] [out.json]     which commands of Chrome's DevTools protocol does webfold dispatch?
//!   cdp-coverage platform [out.json]                     which web-platform globals/behaviours exist in webfold vs Chrome?
//!
//! Env: WEBFOLD_BIN (both), CHROME_BIN (platform). See README.md.
mod cdp;

use cdp::*;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;
use tokio::time::sleep;

const GLOBALS: &str = "Worker SharedWorker WebAssembly OffscreenCanvas HTMLCanvasElement ImageData ImageBitmap createImageBitmap IntersectionObserver ResizeObserver MutationObserver PerformanceObserver
 BroadcastChannel MessageChannel structuredClone queueMicrotask requestAnimationFrame requestIdleCallback IndexedDB indexedDB caches CacheStorage crypto.subtle TextEncoder TextDecoder URL URLSearchParams AbortController
 FormData Blob File FileReader FileList Headers Request Response ReadableStream WritableStream TransformStream CompressionStream DecompressionStream Intl Temporal WeakRef FinalizationRegistry Atomics SharedArrayBuffer
 customElements ShadowRoot HTMLTemplateElement HTMLSlotElement Range Selection DOMParser XMLSerializer XPathEvaluator XSLTProcessor CSSStyleSheet CSS.supports matchMedia getComputedStyle IntersectionObserverEntry
 Notification PushManager navigator.serviceWorker navigator.clipboard navigator.geolocation navigator.mediaDevices navigator.permissions navigator.storage navigator.locks navigator.userAgentData navigator.hardwareConcurrency
 speechSynthesis RTCPeerConnection MediaRecorder AudioContext Audio HTMLVideoElement HTMLAudioElement WebGLRenderingContext WebGL2RenderingContext GPU navigator.gpu EventSource WebSocket WebTransport
 history.pushState Navigation navigation PaymentRequest CredentialsContainer navigator.credentials FontFace document.fonts document.startViewTransition Highlight CSS.registerProperty trustedTypes";

const BEHAVIOURS: &[&str] = &[
    "(()=>{var c=document.createElement('canvas');return !!(c.getContext&&c.getContext('2d'))})()",
    "(()=>{var c=document.createElement('canvas');var x=c.getContext('2d');x.fillStyle='#f00';x.fillRect(0,0,2,2);return x.getImageData(0,0,1,1).data[0]===255})()",
    "(()=>{try{return new Worker(URL.createObjectURL(new Blob(['postMessage(1)'])))instanceof Worker}catch(e){return false}})()",
    "(()=>{try{return WebAssembly.validate(new Uint8Array([0,97,115,109,1,0,0,0]))}catch(e){return false}})()",
    "(()=>{class A{#p=1;static s=2;get p(){return this.#p}};return new A().p===1&&A.s===2})()",
    "(()=>{try{return eval('async function f(){await 1}; 1??2; 1n+1n')===2n}catch(e){return false}})()",
    "[3,1,2].toSorted().join()==='1,2,3'&&Object.groupBy([1,2],x=>x%2?'o':'e').o[0]===1",
    "(()=>{var d=document.createElement('div');d.attachShadow({mode:'open'}).innerHTML='<b>x</b>';return d.shadowRoot.querySelector('b').textContent==='x'})()",
    "(()=>{class E extends HTMLElement{};customElements.define('x-e',E);return document.createElement('x-e') instanceof E})()",
    "(()=>{var d=document.createElement('div');document.body.appendChild(d);d.style.cssText='width:50px;height:20px';var r=d.getBoundingClientRect();return r.width===50&&r.height===20})()",
    "(()=>{var d=document.createElement('div');d.style.cssText='display:grid;grid-template-columns:1fr 2fr;width:300px';d.innerHTML='<i>a</i><i>b</i>';document.body.appendChild(d);var k=d.children;return Math.abs(k[1].getBoundingClientRect().width-200)<1})()",
    "(()=>{var d=document.createElement('div');d.style.cssText='width:100px;--w:40px;width:calc(var(--w) + 10px)';document.body.appendChild(d);return d.getBoundingClientRect().width===50})()",
    "(()=>{var d=document.createElement('div');d.style.cssText='position:sticky;top:0';return getComputedStyle(d).position==='sticky'})()",
    "matchMedia('(min-width: 1px)').matches===true",
    "(()=>{var s=document.createElement('style');s.textContent='p::before{content:\"x\"}';document.head.appendChild(s);return getComputedStyle(document.body,'::before')!==null})()",
    "(()=>{var i=new Image();return typeof i.decode==='function'})()",
    "(()=>{var m=new MutationObserver(()=>{});m.observe(document.body,{childList:true});return true})()",
    "typeof document.createElement('video').canPlayType==='function'&&document.createElement('video').canPlayType('video/mp4')!==undefined",
];

/// Commands that end the browser or its target are never sent.
const SKIP: [&str; 8] = ["Browser.close", "Browser.crash", "Browser.crashGpuProcess", "Target.closeTarget", "Target.disposeBrowserContext", "Page.crash", "Page.close", "Inspector.disable"];

/// Serialise like Python's `json.dump(obj, indent=N)` for a flat map or a map of maps, so the output files are byte-comparable.
fn dump_flat(rows: &[(String, String)]) -> String {
    let body: Vec<String> = rows.iter().map(|(k, v)| format!("{}: {}", Value::String(k.clone()), Value::String(v.clone()))).collect();
    format!("{{\n{}\n}}", body.join(",\n"))
}

async fn commands(protocol: &Path, out: &Path) -> Res<()> {
    let bin = std::env::var("WEBFOLD_BIN").unwrap_or_else(|_| "webfold".into());
    let proto: Value = serde_json::from_slice(&std::fs::read(protocol)?)?;
    let port = free_port();
    let eng = Engine::spawn(&[bin, "headless".into(), "serve".into(), port.to_string()], port)?;
    let res = async {
        sleep(Duration::from_millis(1500)).await;
        let mut c = Cdp::connect(&eng.ws_url().await?).await?;
        let s = c.new_page().await?;
        let mut rows: Vec<(String, String)> = vec![];
        for dom in proto["domains"].as_array().ok_or("no domains")? {
            for cmd in dom["commands"].as_array().into_iter().flatten() {
                let m = format!("{}.{}", dom["domain"].as_str().unwrap(), cmd["name"].as_str().unwrap());
                if SKIP.contains(&m.as_str()) {
                    rows.push((m, "skipped".into()));
                    continue;
                }
                let mut st = "?";
                // once on the page session, once at the browser level; -32601 on both is "missing"
                for sid in [Some(s.as_str()), None] {
                    match c.call_t(&m, json!({}), sid, 4.0).await {
                        Err(e) if e.to_string().starts_with("timeout") => st = "timeout",
                        Err(e) => return Err(e),
                        Ok(r) => {
                            if r["error"]["code"].as_i64() == Some(-32601) {
                                st = "missing";
                            } else {
                                st = "present";
                                break;
                            }
                        }
                    }
                }
                rows.push((m, st.into()));
            }
        }
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(rows)
    }
    .await;
    eng.stop().await;
    let rows = res?;
    std::fs::write(out, dump_flat(&rows))?;
    let count = |s: &str| rows.iter().filter(|(_, v)| v == s).count();
    println!("commands {}: present {}, missing {}, skipped {}, timeout {}", rows.len(), count("present"), count("missing"), count("skipped"), count("timeout"));
    Ok(())
}

async fn run_probes(cmd: Vec<String>, port: u16, probes: &[String]) -> Res<BTreeMap<String, bool>> {
    let eng = Engine::spawn(&cmd, port)?;
    let res = async {
        let mut c = Cdp::connect(&eng.ws_url().await?).await?;
        let s = c.new_page().await?;
        let mut out = BTreeMap::new();
        for e in probes {
            let r = c.call_t("Runtime.evaluate", json!({"expression": e, "returnByValue": true}), Some(&s), 10.0).await;
            out.insert(e.clone(), r.map(|r| r["result"]["result"]["value"] == json!(true)).unwrap_or(false));
        }
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(out)
    }
    .await;
    eng.stop().await;
    res
}

async fn platform(out: Option<&str>) -> Res<()> {
    let probes: Vec<String> = GLOBALS.split_whitespace().map(|n| format!("typeof {n}!=='undefined'")).chain(BEHAVIOURS.iter().map(|s| s.to_string())).collect();
    let (cp, wp) = (free_port(), free_port());
    let tmp = std::env::temp_dir().join(format!("cdp-coverage-chrome-{cp}"));
    let chrome_bin = std::env::var("CHROME_BIN").map_err(|_| "CHROME_BIN not set")?;
    let chrome_cmd = vec![chrome_bin, "--headless=new".into(), "--no-sandbox".into(), "--disable-gpu".into(), format!("--remote-debugging-port={cp}"), format!("--user-data-dir={}", tmp.display()), "about:blank".into()];
    let chrome = run_probes(chrome_cmd, cp, &probes).await;
    let _ = std::fs::remove_dir_all(&tmp);
    let chrome = chrome?;
    let wf_bin = std::env::var("WEBFOLD_BIN").map_err(|_| "WEBFOLD_BIN not set")?;
    let webfold = run_probes(vec![wf_bin, "headless".into(), "serve".into(), wp.to_string()], wp, &probes).await?;
    if let Some(p) = out {
        // same layout as Python's json.dump(indent=1)
        let rows: Vec<String> = probes.iter().map(|k| format!(" {}: {{\n  \"chrome\": {},\n  \"webfold\": {}\n }}", Value::String(k.clone()), chrome[k], webfold[k])).collect();
        std::fs::write(p, format!("{{\n{}\n}}", rows.join(",\n")))?;
    }
    let both = probes.iter().filter(|k| chrome[*k] && webfold[*k]).count();
    println!("probes {}: chrome true {}, webfold true {}, both {both}", probes.len(), chrome.values().filter(|v| **v).count(), webfold.values().filter(|v| **v).count());
    println!("chrome true, webfold not:");
    for k in probes.iter().filter(|k| chrome[*k] && !webfold[*k]) {
        println!("   {}", k.chars().take(110).collect::<String>());
    }
    let wf_only: Vec<String> = probes.iter().filter(|k| webfold[*k] && !chrome[*k]).map(|k| k.chars().take(60).collect()).collect();
    println!("webfold true, chrome not: {wf_only:?}");
    Ok(())
}

#[tokio::main]
async fn main() -> Res<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let default_proto = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/protocol.json");
    match a.first().map(String::as_str) {
        Some("commands") => {
            let proto = a.get(1).map(Path::new).unwrap_or(&default_proto);
            commands(proto, Path::new(a.get(2).map(String::as_str).unwrap_or("coverage.json"))).await
        }
        Some("platform") => platform(a.get(1).map(String::as_str)).await,
        _ => {
            eprintln!("usage: cdp-coverage commands [protocol.json] [coverage.json] | platform [platform.json]");
            std::process::exit(2);
        }
    }
}
