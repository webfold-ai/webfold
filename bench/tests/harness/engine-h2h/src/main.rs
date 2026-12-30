//! Model-free engine head-to-head: webfold, Chrome, Moli, Lightpanda and Blood Browser serving CDP on identical local fixtures.
//!
//!   WEBFOLD_BIN=… CHROME_BIN=… MOLI_BIN=… LIGHTPANDA_BIN=… \
//!     cargo run --release -p webfold-engine-h2h -- [--repeats 3] [--warm 40] [--workers 8] [--per-worker 10] [--engines a,b] [--json out.json]
//!
//! Per engine, on a fresh process each repeat: cold start (spawn -> /json/version answers), first task, warm task median and p95,
//! concurrent throughput (W workers x N tasks, one connection per worker), resident memory and CPU time of the whole process tree
//! after the run, and correctness (every task asserts what the page rendered; failures are counted and listed).
//! A task = new target, navigate to /app, poll until the page's script has built 200 rows and fetched /api/data, run six feature
//! probes, read the result back, close the target. Nothing here calls a model. Read ratios, not digits.
//! An engine whose variable is unset is skipped.
#[path = "../../../../provenance.rs"]
mod provenance;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;

const APP: &str = r##"<!doctype html><html><head><meta charset=utf-8><title>loading</title></head><body>
<ul id=rows></ul><div id=out></div><div id=probe></div>
<script>
var ul=document.getElementById('rows');
for (var i=0;i<200;i++){var li=document.createElement('li');li.className='row';li.textContent='row '+i;ul.appendChild(li);}
fetch('/api/data').then(function(r){return r.json()}).then(function(d){
  document.getElementById('out').textContent=String(d.answer);
  var p={};
  p.timer=false; setTimeout(function(){p.timer=true},20);
  try{localStorage.setItem('k','v');p.storage=localStorage.getItem('k')==='v'}catch(e){p.storage=false}
  p.query=document.querySelectorAll('li.row:nth-child(even)').length===100;
  p.parser=(new DOMParser()).parseFromString('<b>x</b>','text/html').querySelector('b').textContent==='x';
  p.json=JSON.stringify({a:[1,2]})==='{"a":[1,2]}';
  p.regex='a1b22'.replace(/\d+/g,'#')==='a#b#';
  setTimeout(function(){window.__probe=p;document.title='app-ready'},60);
}).catch(function(e){document.title='failed:'+e});
</script></body></html>"##;

const CHECK: &str = "document.title.indexOf('failed:')==0?JSON.stringify({failed:document.title}):document.title==='app-ready'?JSON.stringify({rows:document.querySelectorAll('li.row').length,out:document.getElementById('out').textContent,probe:window.__probe}):null";

/// Loopback fixture. Keep-alive HTTP/1.1; a request is complete at its blank line and may arrive in several segments;
/// every response goes out in ONE write with TCP_NODELAY (two writes stall ~40 ms on Nagle / delayed ACK).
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
                    let (body, ctype) = if path.starts_with("/api/data") {
                        ("{\"answer\":42}", "application/json")
                    } else if path.starts_with("/app") {
                        (APP, "text/html")
                    } else {
                        ("<!doctype html><title>blank</title>", "text/html")
                    };
                    let mut out = format!("HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
                    out.extend_from_slice(body.as_bytes());
                    if c.write_all(&out).is_err() {
                        return;
                    }
                }
            });
        }
    });
    port
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn getconf(name: &str, default: f64) -> f64 {
    Command::new("getconf").arg(name).output().ok().and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok()).unwrap_or(default)
}

/// pid and all its descendants, from /proc.
fn tree(pid: u32) -> Vec<u32> {
    let mut kids: std::collections::HashMap<u32, Vec<u32>> = Default::default();
    if let Ok(rd) = std::fs::read_dir("/proc") {
        for d in rd.flatten() {
            let name = d.file_name().to_string_lossy().into_owned();
            let Ok(p) = name.parse::<u32>() else { continue };
            let Ok(st) = std::fs::read_to_string(format!("/proc/{p}/stat")) else { continue };
            let Some(i) = st.rfind(')') else { continue };
            if let Some(ppid) = st[i + 2..].split_whitespace().nth(1).and_then(|x| x.parse::<u32>().ok()) {
                kids.entry(ppid).or_default().push(p);
            }
        }
    }
    let (mut out, mut todo) = (vec![], vec![pid]);
    while let Some(p) = todo.pop() {
        out.push(p);
        if let Some(k) = kids.get(&p) {
            todo.extend(k);
        }
    }
    out
}

/// (resident MB, CPU seconds) summed over the process tree.
fn footprint(pid: u32) -> (f64, f64) {
    let (page, hz) = (getconf("PAGESIZE", 4096.0), getconf("CLK_TCK", 100.0));
    let (mut rss, mut cpu) = (0.0, 0.0);
    for p in tree(pid) {
        let Ok(m) = std::fs::read_to_string(format!("/proc/{p}/statm")) else { continue };
        let Ok(st) = std::fs::read_to_string(format!("/proc/{p}/stat")) else { continue };
        let Some(i) = st.rfind(')') else { continue };
        let f: Vec<&str> = st[i + 2..].split_whitespace().collect();
        let (Some(r), Some(u), Some(s)) = (m.split_whitespace().nth(1).and_then(|x| x.parse::<f64>().ok()), f.get(11).and_then(|x| x.parse::<f64>().ok()), f.get(12).and_then(|x| x.parse::<f64>().ok())) else { continue };
        rss += r * page;
        cpu += (u + s) / hz;
    }
    (rss / 1e6, cpu)
}

fn command(engine: &str, bin: &str, port: u16, tmp: &str) -> Command {
    let mut c = Command::new(bin);
    match engine {
        "webfold" => c.args(["headless", "serve", &port.to_string()]),
        "chrome" => c.args(["--headless=new", "--no-sandbox", "--disable-gpu", &format!("--remote-debugging-port={port}"), &format!("--user-data-dir={tmp}"), "about:blank"]),
        "moli" => c.args(["serve", "--port", &port.to_string()]),
        "lightpanda" => c.args(["serve", "--host", "127.0.0.1", "--port", &port.to_string()]),
        "blood" => c.args(["serve", "--cdp", "--host", "127.0.0.1", "--port", &port.to_string()]),
        other => panic!("unknown engine {other}"),
    };
    // ENGINE_H2H_LOGS=dir keeps each engine's stderr in dir/<engine>-<port>.log (to see why an engine died); otherwise it is discarded
    let log = std::env::var("ENGINE_H2H_LOGS").ok().and_then(|d| std::fs::File::create(format!("{d}/{engine}-{port}.log")).ok());
    c.stdout(Stdio::null()).stderr(log.map(Stdio::from).unwrap_or_else(Stdio::null)).process_group(0);
    c
}

/// GET /json/version over a plain socket (HTTP/1.1 with Connection: close; Chrome drops HTTP/1.0 requests), 1 s timeout.
fn version(port: u16) -> Option<Value> {
    let addr = format!("127.0.0.1:{port}").parse().ok()?;
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(1)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(1))).ok()?;
    s.write_all(format!("GET /json/version HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").as_bytes()).ok()?;
    // read until the response is complete: some engines keep the connection open despite `Connection: close`
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let at = loop {
        let n = s.read(&mut chunk).ok()?;
        if n == 0 {
            break buf.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(h) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..h]).to_lowercase();
            let len = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok());
            let done = match len {
                Some(len) => buf.len() >= h + 4 + len,
                None => head.contains("chunked") && buf.ends_with(b"0\r\n\r\n"),
            };
            if done {
                break h + 4;
            }
        }
    };
    // the JSON object, whether or not the body is chunked (chunk sizes sit outside the braces)
    let body = &buf[at..];
    let (a, b) = (body.iter().position(|c| *c == b'{')?, body.iter().rposition(|c| *c == b'}')?);
    serde_json::from_slice(&body[a..=b]).ok()
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

struct Cdp {
    ws: Ws,
    next: u64,
}

impl Cdp {
    async fn connect(url: &str) -> Result<Cdp, String> {
        let (ws, _) = tokio_tungstenite::connect_async(url).await.map_err(|e| format!("connect: {e}"))?;
        Ok(Cdp { ws, next: 0 })
    }

    async fn call(&mut self, method: &str, params: Value, session: Option<&str>, timeout: u64) -> Result<Value, String> {
        self.next += 1;
        let id = self.next;
        let mut m = json!({"id": id, "method": method, "params": params});
        if let Some(s) = session {
            m["sessionId"] = json!(s);
        }
        let fut = async {
            self.ws.send(Message::Text(m.to_string())).await.map_err(|e| format!("{method}: send: {e}"))?;
            loop {
                match self.ws.next().await {
                    Some(Ok(Message::Text(t))) => {
                        let v: Value = serde_json::from_str(&t).map_err(|e| format!("{method}: json: {e}"))?;
                        if v["id"] == id {
                            return Ok(v);
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => return Err(format!("{method}: connection closed")),
                    Some(Ok(_)) => {} // binary, ping (answered by the library), pong
                    Some(Err(e)) => return Err(format!("{method}: {e}")),
                }
            }
        };
        let r = tokio::time::timeout(Duration::from_secs(timeout), fut).await.map_err(|_| format!("{method}: timed out"))??;
        if let Some(e) = r.get("error") {
            return Err(format!("{method}: {}", e["message"].as_str().map(str::to_string).unwrap_or_else(|| e.to_string())));
        }
        Ok(r)
    }
}

/// One unit of work. Ok(None) = success, Ok(Some(why)) = the page was wrong, Err = protocol failure.
async fn task(c: &mut Cdp, url: &str) -> Result<Option<String>, String> {
    let t = c.call("Target.createTarget", json!({"url": "about:blank"}), None, 20).await?;
    let tid = t["result"]["targetId"].as_str().ok_or("no targetId")?.to_string();
    let r = task_in(c, &tid, url).await;
    let _ = c.call("Target.closeTarget", json!({"targetId": tid}), None, 5).await;
    r
}

async fn task_in(c: &mut Cdp, tid: &str, url: &str) -> Result<Option<String>, String> {
    let a = c.call("Target.attachToTarget", json!({"targetId": tid, "flatten": true}), None, 20).await?;
    let s = a["result"]["sessionId"].as_str().ok_or("no sessionId")?.to_string();
    c.call("Page.enable", json!({}), Some(&s), 20).await?;
    c.call("Runtime.enable", json!({}), Some(&s), 20).await?;
    c.call("Page.navigate", json!({"url": url}), Some(&s), 20).await?;
    let end = Instant::now() + Duration::from_secs(15);
    while Instant::now() < end {
        let r = c.call("Runtime.evaluate", json!({"expression": CHECK, "returnByValue": true}), Some(&s), 20).await?;
        if let Some(v) = r["result"]["result"]["value"].as_str().filter(|v| !v.is_empty()) {
            let d: Value = serde_json::from_str(v).map_err(|e| format!("probe json: {e}"))?;
            if let Some(f) = d.get("failed") {
                return Ok(Some(format!("page script {}", f.as_str().unwrap_or(""))));
            }
            if d["rows"].as_i64() != Some(200) {
                return Ok(Some(format!("rows={}", d["rows"])));
            }
            if d["out"].as_str() != Some("42") {
                return Ok(Some(format!("fetch result={}", d["out"])));
            }
            let bad: Vec<&str> = ["timer", "storage", "query", "parser", "json", "regex"].into_iter().filter(|k| d["probe"][*k].as_bool() != Some(true)).collect();
            return Ok(if bad.is_empty() { None } else { Some(format!("probe failed: {}", bad.join(","))) });
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    Ok(Some("timeout waiting for the page".into()))
}

struct Args {
    repeats: usize,
    warm: usize,
    workers: usize,
    per_worker: usize,
}

/// Timed task: (ms, ok); failures are pushed onto `fails`.
async fn timed(c: &mut Cdp, app: &str, fails: &Mutex<Vec<String>>) -> (f64, bool) {
    let t = Instant::now();
    let (ok, why) = match task(c, app).await {
        Ok(None) => (true, String::new()),
        Ok(Some(w)) => (false, w),
        Err(e) => (false, format!("RuntimeError: {e}")),
    };
    if !ok {
        fails.lock().unwrap().push(why);
    }
    (t.elapsed().as_secs_f64() * 1000.0, ok)
}

fn median(v: &[f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = s.len();
    Some(if n % 2 == 1 { s[n / 2] } else { (s[n / 2 - 1] + s[n / 2]) / 2.0 })
}

async fn run_engine(engine: &str, bin: &str, fixture_port: u16, a: &Args, tmp: &str) -> Value {
    let port = free_port();
    let mut failures: Vec<String> = vec![];
    let mut repeats: Vec<Value> = vec![];
    for rep in 0..a.repeats {
        let mut r = serde_json::Map::new();
        let t0 = Instant::now();
        let mut proc: Child = match command(engine, bin, port, &format!("{tmp}/{engine}-{rep}")).spawn() {
            Ok(p) => p,
            Err(e) => {
                failures.push(format!("rep {rep}: spawn {bin}: {e}"));
                continue;
            }
        };
        let pid = proc.id();
        let outcome: Result<bool, String> = async {
            let mut info = None;
            while t0.elapsed() < Duration::from_secs(30) {
                if let Some(i) = tokio::task::spawn_blocking(move || version(port)).await.unwrap() {
                    info = Some(i);
                    break;
                }
                if proc.try_wait().ok().flatten().is_some() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            let Some(info) = info else { return Ok(false) };
            r.insert("cold_start_ms".into(), json!(t0.elapsed().as_secs_f64() * 1000.0));
            let url = info["webSocketDebuggerUrl"].as_str().ok_or("no webSocketDebuggerUrl")?.replace("0.0.0.0", "127.0.0.1");
            let app = format!("http://127.0.0.1:{fixture_port}/app");
            let mut cdp = Cdp::connect(&url).await?;
            let fails = Arc::new(Mutex::new(Vec::<String>::new()));
            let (ms, ok) = timed(&mut cdp, &app, &fails).await;
            r.insert("first_task_ms".into(), json!(ms));
            r.insert("first_task_ok".into(), json!(ok));
            let mut lat = vec![];
            for _ in 0..a.warm {
                let (ms, ok) = timed(&mut cdp, &app, &fails).await;
                if ok {
                    lat.push(ms);
                }
            }
            if !lat.is_empty() {
                lat.sort_by(|a, b| a.partial_cmp(b).unwrap());
                r.insert("warm_median_ms".into(), json!(median(&lat)));
                r.insert("warm_p95_ms".into(), json!(lat[(lat.len() - 1).min((lat.len() as f64 * 0.95) as usize)]));
            }
            let t1 = Instant::now();
            let mut hs = vec![];
            for _ in 0..a.workers {
                let (url, app, fails, n) = (url.clone(), app.clone(), fails.clone(), a.per_worker);
                // each concurrent session has its own connection to the browser, as separate clients would
                hs.push(tokio::spawn(async move {
                    let mut done = vec![];
                    match Cdp::connect(&url).await {
                        Ok(mut c) => {
                            for _ in 0..n {
                                done.push(timed(&mut c, &app, &fails).await.1);
                            }
                            let _ = c.ws.close(None).await;
                        }
                        Err(e) => { fails.lock().unwrap().push(format!("worker: {e}")); done.resize(n, false); },
                    }
                    done
                }));
            }
            let mut done = vec![];
            for h in hs {
                done.extend(h.await.map_err(|e| e.to_string())?);
            }
            let wall = t1.elapsed().as_secs_f64();
            let okn = done.iter().filter(|x| **x).count();
            r.insert("concurrent_tasks".into(), json!(done.len()));
            r.insert("concurrent_ok".into(), json!(okn));
            r.insert("concurrent_wall_s".into(), json!(wall));
            r.insert("concurrent_tasks_per_s".into(), json!(if wall > 0.0 { okn as f64 / wall } else { 0.0 }));
            let (rss, cpu) = footprint(pid);
            r.insert("rss_mb".into(), json!(rss));
            r.insert("cpu_s".into(), json!(cpu));
            let fl = fails.lock().unwrap().clone();
            let warm_ok = lat.len();
            r.insert("task_failures".into(), json!((!ok) as usize + (a.warm - warm_ok) + (a.workers * a.per_worker - okn)));
            let mut uniq = fl.clone();
            uniq.sort();
            uniq.dedup();
            for f in uniq {
                failures.push(format!("rep {rep}: {f} (x{})", fl.iter().filter(|x| **x == f).count()));
            }
            let _ = cdp.ws.close(None).await;
            Ok(true)
        }
        .await;
        match outcome {
            Ok(true) => {}
            Ok(false) => {
                failures.push(format!("rep {rep}: no CDP endpoint"));
                let _ = Command::new("kill").args(["-9", "--", &format!("-{pid}")]).status();
                let _ = proc.wait();
                continue;
            }
            Err(e) => failures.push(format!("rep {rep}: {e}")),
        }
        let _ = Command::new("kill").args(["-9", "--", &format!("-{pid}")]).status();
        let _ = proc.wait();
        tokio::time::sleep(Duration::from_millis(300)).await;
        repeats.push(Value::Object(r));
    }
    json!({"engine": engine, "failures": failures, "repeats": repeats})
}

fn med(runs: &[Value], key: &str) -> Option<f64> {
    median(&runs.iter().filter_map(|r| r[key].as_f64()).collect::<Vec<_>>())
}

fn fmt(v: Option<f64>, d: usize) -> String {
    v.map(|v| format!("{v:.d$}")).unwrap_or_else(|| "n/a".into())
}

#[tokio::main]
async fn main() {
    let argv: Vec<String> = std::env::args().collect();
    let flag = |k: &str| argv.iter().position(|a| a == k).and_then(|i| argv.get(i + 1)).cloned();
    let num = |k: &str, d: usize| flag(k).map(|v| v.parse().unwrap_or_else(|_| panic!("{k} wants a number"))).unwrap_or(d);
    let a = Args { repeats: num("--repeats", 3), warm: num("--warm", 40), workers: num("--workers", 8), per_worker: num("--per-worker", 10) };
    let engines = flag("--engines").unwrap_or_else(|| "webfold,chrome,moli,lightpanda,blood".into());
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let bins = [("webfold", env("WEBFOLD_BIN")), ("chrome", env("CHROME_BIN")), ("moli", env("MOLI_BIN")), ("lightpanda", env("LIGHTPANDA_BIN")), ("blood", env("BLOOD_BIN"))];
    let fp = fixture();
    let tmp = std::env::temp_dir().join(format!("engine-h2h-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let tmp = tmp.to_string_lossy().into_owned();
    let mut results: Vec<Value> = vec![];
    for e in engines.split(',') {
        let Some(bin) = bins.iter().find(|(n, _)| *n == e).and_then(|(_, b)| b.clone()) else {
            eprintln!("skip {e}: no binary in env");
            results.push(json!({"engine": e, "status":"unavailable", "failures": [], "repeats": []}));
            continue;
        };
        eprintln!("== {e}");
        let provenance = if e == "webfold" {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..");
            Some(provenance::require_current(&bin, &root).unwrap_or_else(|err| panic!("Refusing stale/unverified Webfold binary: {err}")))
        } else { None };
        let mut result = run_engine(e, &bin, fp, &a, &tmp).await;
        if let Some(p) = provenance { result["provenance"] = p; }
        results.push(result);
    }
    println!("\nrepeats={} warm={} concurrent={}x{}, medians over repeats\n", a.repeats, a.warm, a.workers, a.per_worker);
    println!("| engine | cold start ms | first task ms | warm median ms | warm p95 ms | concurrent tasks/s | RSS MB | CPU s | task failures |");
    println!("|---|---|---|---|---|---|---|---|---|");
    for r in &results {
        let rr = r["repeats"].as_array().unwrap();
        if r["status"] == "unavailable" { println!("| {} | unavailable | - | - | - | - | - | - | not run |", r["engine"].as_str().unwrap()); continue; }
        let expected = a.repeats * (1 + a.warm + a.workers * a.per_worker);
        let complete: u64 = rr.iter().filter(|x| x["task_failures"].is_number()).map(|x| (1 + a.warm + a.workers * a.per_worker) as u64 - x["task_failures"].as_u64().unwrap()).sum();
        let failed = expected as u64 - complete;
        println!(
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} of {} |",
            r["engine"].as_str().unwrap(),
            fmt(med(rr, "cold_start_ms"), 0),
            fmt(med(rr, "first_task_ms"), 0),
            fmt(med(rr, "warm_median_ms"), 1),
            fmt(med(rr, "warm_p95_ms"), 1),
            fmt(med(rr, "concurrent_tasks_per_s"), 1),
            fmt(med(rr, "rss_mb"), 0),
            fmt(med(rr, "cpu_s"), 1),
            failed,
            expected
        );
    }
    for r in &results {
        let f = r["failures"].as_array().unwrap();
        if !f.is_empty() {
            println!("\n{} failures:", r["engine"].as_str().unwrap());
            for x in f {
                println!("  - {}", x.as_str().unwrap());
            }
        }
    }
    if let Some(p) = flag("--json") {
        use std::io::Write as _;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(p).expect("new result path required");
        f.write_all(serde_json::to_string_pretty(&results).unwrap().as_bytes()).unwrap();
    }
    let _ = std::fs::remove_dir_all(&tmp);
}
