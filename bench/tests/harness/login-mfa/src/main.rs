//! login-mfa lane: `webfold login`, TOTP and persisted profiles against a local fixture site.
//! Rust port of bench/tests/login-mfa/{run,generic,limits,profile}.sh and fixture.py. lane.mjs (unmodified puppeteer-core driving
//! webfold's CDP server) stays JavaScript on purpose: its job is to exercise that client.
//!
//! usage: login-mfa [lane|generic|limits|profile ...]      (default: all four)
//! env:   WEBFOLD_BIN (default webfold), WEBFOLD_MCP (default webfold-mcp), NODE (default node), PUPPETEER (node_modules with puppeteer-core)
mod fixture;
use fixture::Fixture;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::time::{sleep, timeout};

const SECRET: &str = "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP";
type E = Box<dyn std::error::Error + Send + Sync>;

#[derive(Default)]
struct Rep {
    pass: u32,
    fail: u32,
}
impl Rep {
    fn check(&mut self, name: &str, ok: bool, detail: &str) {
        if ok {
            self.pass += 1;
            println!("PASS {name}{}", if detail.is_empty() { String::new() } else { format!("  {detail}") });
        } else {
            self.fail += 1;
            println!("FAIL {name}{}", if detail.is_empty() { String::new() } else { format!(": {detail}") });
        }
    }
}

struct Cfg {
    bin: String,
    mcp: String,
    node: String,
    lane_js: PathBuf,
    puppeteer: Option<String>,
}

/// One scenario: its own work dir, kleis store and seed, as each .sh script made its own.
struct Sc<'a> {
    cfg: &'a Cfg,
    work: PathBuf,
    seed: String,
    profile_seed: Option<String>,
    kids: Vec<Child>,
}
impl Drop for Sc<'_> {
    fn drop(&mut self) {
        for k in self.kids.iter_mut() {
            let _ = k.start_kill();
        }
        let _ = std::fs::remove_dir_all(&self.work);
    }
}

fn rand_tag() -> String {
    let mut b = [0u8; 8];
    std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut b)).unwrap();
    b.iter().map(|x| format!("{x:02x}")).collect()
}
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}
async fn port_up(port: u16) -> bool {
    for _ in 0..50 {
        if tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
            return true;
        }
        sleep(Duration::from_millis(200)).await;
    }
    false
}
async fn http_get(port: u16, path: &str) -> Result<String, E> {
    use tokio::io::AsyncReadExt;
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await?;
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").as_bytes()).await?;
    let mut raw = Vec::new();
    timeout(Duration::from_secs(10), s.read_to_end(&mut raw)).await??;
    let t = String::from_utf8_lossy(&raw).into_owned();
    Ok(t.split_once("\r\n\r\n").map(|x| x.1.to_string()).unwrap_or_default())
}
fn pre_text(html: &str, id: &str) -> Option<String> {
    let open = format!("<pre id={id}>");
    let a = html.find(&open)? + open.len();
    let b = html[a..].find("</pre>")?;
    Some(html[a..a + b].to_string())
}

impl<'a> Sc<'a> {
    fn new(cfg: &'a Cfg, name: &str, profile_seed: bool) -> Sc<'a> {
        let tag = rand_tag();
        let work = std::env::temp_dir().join(format!("login-mfa-{name}-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(work.join("kleis")).unwrap();
        Sc {
            cfg,
            work,
            seed: format!("lane-seed-{}-{tag}", std::process::id()),
            profile_seed: profile_seed.then(|| format!("profile-seed-{}-{tag}", std::process::id())),
            kids: vec![],
        }
    }
    fn cmd(&self, prog: &str) -> Command {
        let mut c = Command::new(prog);
        c.env("WEBFOLD_KLEIS_DIR", self.work.join("kleis")).env("WEBFOLD_KLEIS_SEED", &self.seed).kill_on_drop(true);
        if let Some(p) = &self.profile_seed {
            c.env("WEBFOLD_PROFILE_SEED", p);
        }
        c
    }
    fn wf(&self) -> Command {
        self.cmd(&self.cfg.bin)
    }
    /// `webfold <args>` with `stdin` text; returns (exit code, stdout, stderr).
    async fn run(&self, args: &[&str], stdin: Option<&str>) -> (i32, String, String) {
        let mut c = self.wf();
        c.args(args).stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut ch = match c.spawn() {
            Ok(c) => c,
            Err(e) => return (-1, String::new(), format!("spawn {}: {e}", self.cfg.bin)),
        };
        if let Some(t) = stdin {
            let mut si = ch.stdin.take().unwrap();
            let _ = si.write_all(t.as_bytes()).await;
            drop(si);
        }
        match timeout(Duration::from_secs(60), ch.wait_with_output()).await {
            Ok(Ok(o)) => (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned()),
            _ => (-1, String::new(), "timed out".into()),
        }
    }
    async fn put(&self, name: &str, json_cred: &str) -> bool {
        self.run(&["login-put", name], Some(json_cred)).await.0 == 0
    }
    /// Spawn a long-lived webfold; stderr goes to a log file in the work dir.
    fn spawn_wf(&self, args: &[&str], log: &str) -> Child {
        let f = std::fs::File::create(self.work.join(log)).unwrap();
        self.wf().args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::from(f)).spawn().expect("spawn webfold")
    }
    /// Run lane.mjs against a CDP port; returns (exit code, steps as (name, PASS|FAIL, detail)).
    async fn lane(&self, ws_port: u16, base_port: u16, envs: &[(&str, &str)]) -> (i32, Vec<(String, bool, String)>) {
        let mut c = self.cmd(&self.cfg.node);
        c.arg(&self.cfg.lane_js).env("WS", format!("ws://127.0.0.1:{ws_port}")).env("BASE", format!("http://127.0.0.1:{base_port}")).env("WEBFOLD_BIN", &self.cfg.bin);
        if let Some(p) = &self.cfg.puppeteer {
            c.env("PUPPETEER", p);
        }
        for (k, v) in envs {
            c.env(k, v);
        }
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        let out = match timeout(Duration::from_secs(120), c.output()).await {
            Ok(Ok(o)) => o,
            _ => return (-1, vec![]),
        };
        let steps: Vec<(String, bool, String)> = serde_json::from_slice::<Value>(&out.stdout)
            .ok()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
            .iter()
            .map(|s| (s["n"].as_str().unwrap_or("?").to_string(), s["s"] == "PASS", s["d"].as_str().unwrap_or("").to_string()))
            .collect();
        (out.status.code().unwrap_or(-1), steps)
    }
}

fn report_lane(rep: &mut Rep, tag: &str, code: i32, steps: &[(String, bool, String)], want_steps: usize) {
    for (n, ok, d) in steps {
        rep.check(&format!("{tag}: {n}"), *ok, d);
    }
    rep.check(&format!("{tag}: {want_steps} steps ran, lane exit 0"), steps.len() == want_steps && code == 0, &format!("{} steps, exit {code}", steps.len()));
}

// ---- run.sh -------------------------------------------------------------------------------------------------------------
async fn lane(cfg: &Cfg, rep: &mut Rep) {
    println!("== lane (puppeteer-core: password, then TOTP from kleis) ==");
    let mut sc = Sc::new(cfg, "lane", false);
    let (rc, _, err) = sc.run(&["totp-put", "login-mfa"], Some(SECRET)).await;
    if rc != 0 {
        return rep.check("totp-put login-mfa", false, &err);
    }
    let fx = Fixture::start(SECRET).await;
    let cdp = free_port();
    let k = sc.spawn_wf(&["headless", "serve", &cdp.to_string()], "cdp.log");
    sc.kids.push(k);
    if !port_up(cdp).await {
        return rep.check("webfold headless serve is up", false, "");
    }
    let (code, steps) = sc.lane(cdp, fx.port, &[]).await;
    report_lane(rep, "lane", code, &steps, 8);
}

// ---- generic.sh ---------------------------------------------------------------------------------------------------------
async fn generic(cfg: &Cfg, rep: &mut Rep) {
    println!("== generic login (sites that share nothing but being sign-in pages) ==");
    let sc = Sc::new(cfg, "generic", false);
    let fx = Fixture::start(SECRET).await;
    let b = format!("http://127.0.0.1:{}", fx.port);
    for (n, path, pw) in [("a", "/login", "correct horse"), ("b", "/b/signin", "correct horse"), ("c", "/c/login", "correct horse"), ("d", "/d/login", "correct horse"), ("e", "/b/signin", "WRONG")] {
        let cred = json!({"url": format!("{b}{path}"), "username": "alice", "password": pw, "totp": SECRET}).to_string();
        if !sc.put(n, &cred).await {
            return rep.check(&format!("login-put {n}"), false, "");
        }
    }
    // name, want_state, want_exit, detail substring
    for (name, state, code, sub) in [("a", "authenticated", 0, ""), ("b", "authenticated", 0, ""), ("c", "challenge", 3, "sms_code"), ("d", "failed", 1, "not the credential"), ("e", "failed", 1, "wrong password")] {
        let (rc, out, err) = sc.run(&["login", name], None).await;
        let v: Value = serde_json::from_str(&out).unwrap_or(Value::Null);
        let ok = rc == code && v["state"] == state && (sub.is_empty() || out.to_lowercase().contains(sub));
        let detail = if ok { format!("-> {state}  {} {}", v["steps"], v["detail"].as_str().unwrap_or("")) } else { format!("want {state}/exit {code} {sub}, got exit {rc}: {out} {err}") };
        rep.check(name, ok, &detail);
        let leaked = ["correct horse", "WRONG", "JBSWY3"].iter().any(|s| out.contains(s));
        if leaked {
            rep.check(&format!("{name}: no secret in the output"), false, "a secret appeared in the output");
        }
    }
    // a login with --profile leaves the session in the profile (unsealed here so the cookie name can be read)
    let prof = sc.work.join("p");
    let (rc, _, _) = sc.run(&["login", "a", "--profile", prof.to_str().unwrap()], None).await;
    let cookies = std::fs::read_to_string(prof.join("cookies.json")).unwrap_or_default();
    rep.check("login --profile kept the session cookie", rc == 0 && cookies.contains("\"name\":\"sid\""), "");
    let stats = http_get(fx.port, "/stats").await.ok().and_then(|h| pre_text(&h, "s")).and_then(|s| serde_json::from_str::<Value>(&s).ok()).unwrap_or(Value::Null);
    println!("traps: {stats}");
    rep.check("nothing was typed on the other origin (phish_posts 0)", stats["phish_posts"] == 0, &stats.to_string());
    rep.check("no code was typed into the SMS page (sms_codes 0)", stats["sms_codes"] == 0, &stats.to_string());
}

// ---- limits.sh ----------------------------------------------------------------------------------------------------------
struct Mcp {
    child: Child,
    stdin: tokio::process::ChildStdin,
    out: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
}
impl Mcp {
    async fn rpc(&mut self, id: u64, method: &str, params: Value) -> Result<Value, E> {
        self.stdin.write_all(format!("{}\n", json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).as_bytes()).await?;
        self.stdin.flush().await?;
        loop {
            let line = timeout(Duration::from_secs(60), self.out.next_line()).await??.ok_or("mcp closed stdout")?;
            let d: Value = serde_json::from_str(&line)?;
            if d["id"] == id {
                return Ok(d);
            }
        }
    }
    async fn call(&mut self, id: u64, args: Value) -> Result<Value, E> {
        let r = self.rpc(id, "tools/call", json!({"name": "webfold_login", "arguments": args})).await?;
        Ok(serde_json::from_str(r["result"]["content"][0]["text"].as_str().ok_or("no content text")?)?)
    }
}

async fn limits(cfg: &Cfg, rep: &mut Rep) {
    println!("== limits (script-only sign-in gap, check_url, SMS code via MCP) ==");
    let sc = Sc::new(cfg, "limits", false);
    let fx = Fixture::start(SECRET).await;
    let b = format!("http://127.0.0.1:{}", fx.port);
    let cred = |path: &str, extra: Option<&str>| {
        let mut v = json!({"url": format!("{b}{path}"), "username": "alice", "password": "correct horse"});
        if let Some(c) = extra {
            v["check_url"] = json!(format!("{b}{c}"));
        }
        v.to_string()
    };
    for (n, path, chk) in [("f", "/f/login", None), ("g", "/g/login", None), ("h", "/h/login", None), ("i", "/i/login", Some("/i/app")), ("j", "/j/login", Some("/j/app")), ("jnocheck", "/j/login", None)] {
        if !sc.put(n, &cred(path, chk)).await {
            return rep.check(&format!("login-put {n}"), false, "");
        }
    }
    let login = |name: &'static str| {
        let sc = &sc;
        async move {
            let out = sc.run(&["login", name], None).await.1;
            let v: Value = serde_json::from_str(&out).unwrap_or(Value::Null);
            (out, v)
        }
    };
    // KNOWN GAP (not faked): /f and /g sign in with page-script XHR / fetch(); webfold's engine has no network-capable JS runtime
    // there, so those pages cannot complete. Expected to fail; reported (as a FAIL) if that ever changes.
    for n in ["f", "g"] {
        let (_, v) = login(if n == "f" { "f" } else { "g" }).await;
        if v["state"] == "authenticated" {
            rep.check(&format!("{n} (known gap)"), false, "UNEXPECTED PASS: the engine now runs page-script sign-in; move it to expect");
        } else {
            rep.check(&format!("XFAIL {n} -> {} (known gap: page-script XHR/fetch sign-in)", v["state"].as_str().unwrap_or("?")), true, "");
        }
    }
    for (n, state, sub) in [("i", "authenticated", ""), ("j", "failed", "sent the visitor back"), ("jnocheck", "authenticated", "")] {
        let (out, v) = login(n).await;
        let ok = v["state"] == state && (sub.is_empty() || out.to_lowercase().contains(sub));
        let detail = if ok { format!("-> {state}  {} {}", v["steps"], v["evidence"]) } else { format!("want {state} {sub}, got: {out}") };
        rep.check(n, ok, &detail);
    }
    let (out, v) = login("jnocheck").await;
    rep.check("jnocheck evidence says 0 cookies were set", v["evidence"]["cookies_added"] == 0, &out);

    // /h through one long-lived MCP server: challenge, then the code
    let mut c = sc.cmd(&cfg.mcp);
    c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = match c.spawn() {
        Ok(c) => c,
        Err(e) => return rep.check("h via MCP", false, &format!("cannot start {}: {e}", cfg.mcp)),
    };
    let (stdin, stdout) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
    let mut m = Mcp { child, stdin, out: BufReader::new(stdout).lines() };
    let r: Result<(), E> = async {
        m.rpc(1, "initialize", json!({"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}})).await?;
        let first = m.call(2, json!({"credential": "h"})).await?;
        rep.check("h first call -> challenge sms_code", first["state"] == "challenge" && first["detail"] == "sms_code", &format!("{} {}", first["state"], first["detail"]));
        let sms = pre_text(&http_get(fx.port, "/h/outbox").await?, "o").ok_or("no outbox")?;
        let wrong_code = if sms.starts_with('1') { format!("2{}", &sms[1..]) } else { format!("1{}", &sms[1..]) };
        let wrong = m.call(3, json!({"credential": "h", "code": wrong_code})).await?;
        rep.check("h wrong code -> failed", wrong["state"] == "failed", &format!("{} {}", wrong["state"], wrong["detail"]));
        m.call(4, json!({"credential": "h"})).await?;
        let sms2 = pre_text(&http_get(fx.port, "/h/outbox").await?, "o").ok_or("no outbox")?;
        let right = m.call(5, json!({"credential": "h", "code": sms2})).await?;
        let steps: Vec<&str> = right["steps"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let good = right["state"] == "authenticated" && steps.contains(&"otp_supplied") && !steps.contains(&"navigate");
        rep.check("h supplied code continues on the challenged page -> authenticated", good, &format!("{} {:?}", right["state"], steps));
        Ok(())
    }
    .await;
    if let Err(e) = r {
        rep.check("h via MCP", false, &e.to_string());
    }
    let _ = m.child.start_kill();
}

// ---- profile.sh ---------------------------------------------------------------------------------------------------------
async fn gone(ch: &mut Child) -> bool {
    timeout(Duration::from_secs(5), ch.wait()).await.is_ok()
}
async fn profile(cfg: &Cfg, rep: &mut Rep) {
    println!("== profile (persistence, locking, sealing) ==");
    let sc = Sc::new(cfg, "profile", true);
    let (rc, _, err) = sc.run(&["totp-put", "login-mfa"], Some(SECRET)).await;
    if rc != 0 {
        return rep.check("totp-put login-mfa", false, &err);
    }
    let prof = sc.work.join("profile");
    let prof_s = prof.to_str().unwrap().to_string();
    let fx = Fixture::start(SECRET).await;
    let (p1, p2) = (free_port(), free_port());

    println!("-- 1. log in with a profile");
    let mut s1 = sc.spawn_wf(&["headless", "serve", &p1.to_string(), "--profile", &prof_s], "s1.log");
    if !port_up(p1).await {
        return rep.check("1. server on the profile is up", false, &std::fs::read_to_string(sc.work.join("s1.log")).unwrap_or_default());
    }
    let (code, steps) = sc.lane(p1, fx.port, &[]).await;
    report_lane(rep, "profile 1 login", code, &steps, 8);

    println!("-- 2. a second process cannot take the profile while the first holds it");
    let (rc, _, err) = sc.run(&["headless", "serve", &p2.to_string(), "--profile", &prof_s], None).await;
    rep.check("2. second opener refused", rc != 0 && err.contains("already in use"), &format!("exit {rc}: {err}"));

    println!("-- 3. the token is not in the profile in the clear");
    let ck = std::fs::read_to_string(prof.join("cookies.json")).unwrap_or_default();
    rep.check("3. profile is sealed", ck.lines().next().unwrap_or("").contains("sealed"), "");
    rep.check("3. no cookie names/domains visible in the sealed file", !ck.contains("\"sid\"") && !ck.contains("127.0.0.1"), "");

    println!("-- 4. kill webfold, start a new one on the same profile");
    let _ = s1.start_kill();
    rep.check("4. killed webfold exited", gone(&mut s1).await, "");
    let mut s3 = sc.spawn_wf(&["headless", "serve", &p1.to_string(), "--profile", &prof_s], "s3.log");
    if !port_up(p1).await {
        return rep.check("4. new server on the profile is up", false, &std::fs::read_to_string(sc.work.join("s3.log")).unwrap_or_default());
    }
    let (code, steps) = sc.lane(p1, fx.port, &[("PHASE", "resume")]).await;
    report_lane(rep, "profile 4 resume", code, &steps, 3);
    let _ = Command::new("kill").args(["-TERM", &s3.id().unwrap_or(0).to_string()]).status().await;
    rep.check("4. new webfold stopped on SIGTERM", gone(&mut s3).await, "");

    println!("-- 5. control: a webfold with no profile is signed out");
    let mut s4 = sc.spawn_wf(&["headless", "serve", &p2.to_string()], "s4.log");
    if !port_up(p2).await {
        return rep.check("5. server without a profile is up", false, "");
    }
    let (code, steps) = sc.lane(p2, fx.port, &[("PHASE", "resume"), ("EXPECT", "anonymous")]).await;
    report_lane(rep, "profile 5 anonymous", code, &steps, 3);
    let _ = Command::new("kill").args(["-TERM", &s4.id().unwrap_or(0).to_string()]).status().await;
    gone(&mut s4).await;

    println!("-- 6. wrong seed is refused");
    let mut c = sc.wf();
    c.env("WEBFOLD_PROFILE_SEED", "not-the-seed-0123456789").args(["headless", "serve", &p2.to_string(), "--profile", &prof_s]).stdin(Stdio::null());
    let o = timeout(Duration::from_secs(20), c.output()).await;
    match o {
        Ok(Ok(o)) => {
            let err = String::from_utf8_lossy(&o.stderr).into_owned();
            rep.check("6. wrong seed refused", !o.status.success() && err.contains("wrong seed"), &format!("exit {:?}: {err}", o.status.code()));
        }
        _ => rep.check("6. wrong seed refused", false, "did not exit"),
    }
}

#[tokio::main]
async fn main() {
    let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.to_string());
    let cfg = Cfg {
        bin: env("WEBFOLD_BIN", "webfold"),
        mcp: env("WEBFOLD_MCP", "webfold-mcp"),
        node: env("NODE", "node"),
        lane_js: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("lane.mjs"),
        puppeteer: std::env::var("PUPPETEER").ok(),
    };
    let mut which: Vec<String> = std::env::args().skip(1).collect();
    if which.is_empty() {
        which = ["lane", "generic", "limits", "profile"].iter().map(|s| s.to_string()).collect();
    }
    let mut rep = Rep::default();
    for w in &which {
        match w.as_str() {
            "lane" => lane(&cfg, &mut rep).await,
            "generic" => generic(&cfg, &mut rep).await,
            "limits" => limits(&cfg, &mut rep).await,
            "profile" => profile(&cfg, &mut rep).await,
            other => {
                eprintln!("unknown scenario {other} (lane|generic|limits|profile)");
                std::process::exit(2);
            }
        }
    }
    println!("\n== login-mfa: {} passed, {} failed ==", rep.pass, rep.fail);
    std::process::exit(if rep.fail > 0 { 1 } else { 0 });
}
