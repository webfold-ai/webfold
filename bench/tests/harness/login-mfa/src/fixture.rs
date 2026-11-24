//! The login + TOTP fixture site (Rust port of bench/tests/login-mfa/fixture.py).
//!
//! Password step -> /mfa (cookie `pre`) -> six-digit code -> /account (cookie `sid`), plus the differently shaped sites
//! /b../j that webfold has no adapter for. The TOTP check is an independent RFC 6238 implementation (SHA-1, 30 s, +/-1 step),
//! so a pass means webfold's code generator and an unrelated one agree.
use hmac::{Hmac, Mac};
use sha1::Sha1;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const USER: &str = "alice";
const PASSWORD: &str = "correct horse";

#[derive(Default)]
struct State {
    pre: HashSet<String>,
    sessions: HashSet<String>,
    b_pre: HashSet<String>,
    b_ok: HashSet<String>,
    js_ok: HashSet<String>,
    h_ok: HashSet<String>,
    h_pre: HashSet<String>,
    i_ok: HashSet<String>,
    sms_last: String,
    phish_posts: u32,
    sms_codes: u32,
    wrong_pw_posts: u32,
}

pub struct Fixture {
    pub port: u16,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct Resp {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

fn token(n: usize) -> String {
    let mut b = vec![0u8; n];
    std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut b)).expect("urandom");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn totp_code(key: &[u8], counter: u64) -> String {
    let mut m = Hmac::<Sha1>::new_from_slice(key).unwrap();
    m.update(&counter.to_be_bytes());
    let mac = m.finalize().into_bytes();
    let o = (mac[mac.len() - 1] & 15) as usize;
    let n = u32::from_be_bytes([mac[o], mac[o + 1], mac[o + 2], mac[o + 3]]) & 0x7FFF_FFFF;
    format!("{:06}", n % 1_000_000)
}
fn totp_valid(key: &[u8], c: &str) -> bool {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() / 30;
    [t.wrapping_sub(1), t, t + 1].iter().any(|&s| totp_code(key, s) == c)
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                    out.push(v);
                    i += 2;
                } else {
                    out.push(b'%');
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
fn parse_qs(raw: &[u8]) -> Vec<(String, String)> {
    String::from_utf8_lossy(raw)
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (pct_decode(k), pct_decode(v))
        })
        .collect()
}

fn page(status: u16, title: &str, body: &str, headers: Vec<(String, String)>) -> Resp {
    let html = format!("<!doctype html><title>{title}</title><body><h1 id=h>{title}</h1>{body}</body>");
    let mut h = vec![("Content-Type".to_string(), "text/html; charset=utf-8".to_string())];
    h.extend(headers);
    Resp { status, headers: h, body: html.into_bytes() }
}
fn redirect(to: &str, headers: Vec<(String, String)>) -> Resp {
    let mut h = vec![("Location".to_string(), to.to_string())];
    h.extend(headers);
    Resp { status: 303, headers: h, body: vec![] }
}
fn cookie_hdr(c: String) -> Vec<(String, String)> {
    vec![("Set-Cookie".to_string(), c)]
}

const SPA_JS: &str = r#"<script>
function _done(path){ location.href = path; }
function doLogin(api, next){
  var x = new XMLHttpRequest(); x.open('POST', api);
  x.setRequestHeader('Content-Type', 'application/json');
  x.onload = function(){ if (x.status === 200) { _done(next); } else { document.getElementById('msg').textContent = 'bad credentials'; } };
  x.send(JSON.stringify({user: document.getElementById('u').value, pass: document.getElementById('p').value}));
}
function doLoginFetch(api, next){
  fetch(api, {method: 'POST', headers: {'Content-Type': 'application/json'},
    body: JSON.stringify({user: document.getElementById('u').value, pass: document.getElementById('p').value})})
   .then(function(r){ if (r.status === 200) { _done(next); } else { document.getElementById('msg').textContent = 'bad credentials'; } });
}
</script>"#;

struct Req<'a> {
    method: &'a str,
    path: &'a str,
    headers: &'a [(String, String)],
    body: &'a [u8],
}
impl Req<'_> {
    fn header(&self, k: &str) -> &str {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str()).unwrap_or("")
    }
    fn cookie(&self, name: &str) -> Option<String> {
        for part in self.header("cookie").split(';') {
            let (k, v) = part.trim().split_once('=').unwrap_or((part.trim(), ""));
            if k == name {
                return Some(v.to_string());
            }
        }
        None
    }
}
fn has(set: &HashSet<String>, c: Option<String>) -> bool {
    c.map_or(false, |c| set.contains(&c))
}

const FORM_EP: &str = r#"<form method=post action=%A><input name=email type=email><input name=pw type=password><button>Go</button></form>"#;
fn ep_form(action: &str) -> String {
    FORM_EP.replace("%A", action)
}

fn get(st: &State, r: &Req, port: u16) -> Resp {
    let _ = port;
    let p = r.path;
    match p {
        "/login" => page(200, "Sign in", "<form method=post action=/login><input id=user name=user><input id=pass name=pass type=password><button id=go type=submit>Sign in</button></form>", vec![]),
        "/mfa" => {
            if !has(&st.pre, r.cookie("pre")) {
                return redirect("/login", vec![]);
            }
            page(200, "Verify", "<form method=post action=/mfa><input id=code name=code autocomplete=one-time-code><button id=verify type=submit>Verify</button></form>", vec![])
        }
        "/account" => {
            if !has(&st.sessions, r.cookie("sid")) {
                return redirect("/login", vec![]);
            }
            page(200, "Account", "<p id=who>signed in as alice</p>", vec![])
        }
        "/stats" => page(
            200,
            "stats",
            &format!("<pre id=s>{{\"phish_posts\": {}, \"sms_codes\": {}, \"wrong_pw_posts\": {}}}</pre>", st.phish_posts, st.sms_codes, st.wrong_pw_posts),
            vec![],
        ),
        "/b/signin" => page(200, "Welcome back", "<form method=post action=/b/signin><label for=e>Email or phone</label><input id=e name=identifier type=text><button class=next type=submit>Next</button></form>", vec![]),
        "/b/signin/pwd" => {
            if !has(&st.b_pre, r.cookie("bid")) {
                return redirect("/b/signin", vec![]);
            }
            page(200, "Welcome back", "<form method=post action=/b/signin/pwd><input id=p1 name=Passwd type=password aria-label=\"Enter your password\"><button type=submit>Next</button></form>", vec![])
        }
        "/b/challenge/totp" => {
            if !has(&st.b_pre, r.cookie("bid")) {
                return redirect("/b/signin", vec![]);
            }
            page(200, "2-Step Verification", "<p>Enter the code from your authenticator app.</p><form method=post action=/b/challenge/totp><input name=totpPin autocomplete=one-time-code inputmode=numeric maxlength=6><button type=submit>Verify</button></form>", vec![])
        }
        "/b/home" => {
            if has(&st.b_ok, r.cookie("bsid")) {
                page(200, "Home", "<p>inbox</p>", vec![])
            } else {
                redirect("/b/signin", vec![])
            }
        }
        "/c/login" => page(200, "Sign in", "<form method=post action=/c/login><input name=u autocomplete=username><input name=p type=password><button>Go</button></form>", vec![]),
        "/c/sms" => page(200, "Verify", "<p>We sent a text message to your phone ending in 42. Enter the code.</p><form method=post action=/c/sms><input name=smscode inputmode=numeric maxlength=6><button>Verify</button></form>", vec![]),
        "/d/login" => page(200, "Sign in", "<form method=post action=/d/login><input name=email type=email><input name=pw type=password><button>Go</button></form>", vec![]),
        "/f/login" => page(
            200,
            "Sign in",
            &format!("{SPA_JS}<input id=u placeholder=\"Email\"><input id=p type=password placeholder=\"Password\"><button id=go type=button onclick=\"doLogin('/f/api/login','/f/home')\">Sign in</button><p id=msg></p>"),
            vec![],
        ),
        "/g/login" => page(
            200,
            "Sign in",
            &format!("{SPA_JS}<input id=u type=email placeholder=\"Email\"><input id=p type=password placeholder=\"Password\"><p id=msg></p><script>document.getElementById(\"p\").addEventListener(\"keydown\",function(e){{if(e.key===\"Enter\"){{doLoginFetch(\"/g/api/login\",\"/g/home\")}}}})</script>"),
            vec![],
        ),
        "/f/home" | "/g/home" => {
            if has(&st.js_ok, r.cookie("jsid")) {
                page(200, "Home", "<p>welcome</p>", vec![])
            } else {
                redirect(&format!("{}/login", p.rsplit_once('/').unwrap().0), vec![])
            }
        }
        "/h/login" => page(200, "Sign in", &ep_form("/h/login"), vec![]),
        "/h/sms" => page(200, "Verify", "<p>We sent a text message with a code to your phone.</p><form method=post action=/h/sms><input name=code inputmode=numeric maxlength=6 autocomplete=one-time-code><button>Verify</button></form>", vec![]),
        "/h/outbox" => page(200, "outbox", &format!("<pre id=o>{}</pre>", st.sms_last), vec![]),
        "/h/home" => {
            if has(&st.h_ok, r.cookie("hsid")) {
                page(200, "Home", "<p>welcome</p>", vec![])
            } else {
                redirect("/h/login", vec![])
            }
        }
        "/j/login" => page(200, "Sign in", &ep_form("/j/login"), vec![]),
        "/j/app" => redirect("/j/login", vec![]),
        "/i/login" => page(200, "Sign in", &ep_form("/i/login"), vec![]),
        "/i/app" => {
            if has(&st.i_ok, r.cookie("isid")) {
                page(200, "App", "<p>app</p>", vec![])
            } else {
                redirect("/i/login", vec![])
            }
        }
        "/phish" => page(200, "Sign in again", &ep_form("/phish"), vec![]),
        _ => page(404, "Not found", "", vec![]),
    }
}

fn json_resp(status: u16, body: &str, headers: Vec<(String, String)>) -> Resp {
    let mut h = vec![("Content-Type".to_string(), "application/json".to_string())];
    h.extend(headers);
    Resp { status, headers: h, body: body.as_bytes().to_vec() }
}

fn post(st: &mut State, key: &[u8], r: &Req, port: u16) -> Resp {
    let p = r.path;
    const EXTRA: &[&str] = &["/f/api/login", "/g/api/login", "/h/login", "/h/sms", "/j/login", "/i/login", "/b/signin", "/b/signin/pwd", "/b/challenge/totp", "/c/login", "/c/sms", "/d/login", "/phish"];
    let is_json = r.header("content-type").contains("json");
    let form = if EXTRA.contains(&p) && is_json { vec![] } else { parse_qs(r.body) };
    let f = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
    let ok_creds = |a: &str, b: &str| f(a) == USER && f(b) == PASSWORD;
    let no = |t: &str, cls: &str| page(401, t, &format!("<p class={cls}>no</p>"), vec![]);
    match p {
        "/login" => {
            if f("user") == USER && f("pass") == PASSWORD {
                let tok = token(16);
                st.pre.insert(tok.clone());
                return redirect("/mfa", cookie_hdr(format!("pre={tok}; Path=/; HttpOnly")));
            }
            page(401, "Sign in", "<p id=err>bad credentials</p>", vec![])
        }
        "/mfa" => {
            if has(&st.pre, r.cookie("pre")) && totp_valid(key, &f("code")) {
                let tok = token(16);
                st.sessions.insert(tok.clone());
                return redirect("/account", cookie_hdr(format!("sid={tok}; Path=/; HttpOnly")));
            }
            page(401, "Verify", "<p id=err>bad code</p>", vec![])
        }
        "/f/api/login" | "/g/api/login" => {
            let b: serde_json::Value = serde_json::from_slice(r.body).unwrap_or_default();
            if b["user"] == USER && b["pass"] == PASSWORD {
                let tok = token(8);
                st.js_ok.insert(tok.clone());
                json_resp(200, "{\"ok\":true}", cookie_hdr(format!("jsid={tok}; Path=/")))
            } else {
                json_resp(401, "{\"ok\":false}", vec![])
            }
        }
        "/h/login" => {
            if ok_creds("email", "pw") {
                st.sms_last = format!("{:06}", u32::from_str_radix(&token(4), 16).unwrap() % 1_000_000);
                let tok = token(8);
                st.h_pre.insert(tok.clone());
                return redirect("/h/sms", cookie_hdr(format!("hpre={tok}; Path=/")));
            }
            page(401, "Sign in", "<p class=error>no</p>", vec![])
        }
        "/h/sms" => {
            if has(&st.h_pre, r.cookie("hpre")) && f("code") == st.sms_last {
                let tok = token(8);
                st.h_ok.insert(tok.clone());
                return redirect("/h/home", cookie_hdr(format!("hsid={tok}; Path=/")));
            }
            page(401, "Verify", "<p class=error>That code is not right.</p>", vec![])
        }
        "/j/login" => {
            if ok_creds("email", "pw") {
                page(200, "Welcome", "<p>Welcome back, alice.</p>", vec![])
            } else {
                no("Sign in", "error")
            }
        }
        "/i/login" => {
            if ok_creds("email", "pw") {
                let tok = token(8);
                st.i_ok.insert(tok.clone());
                return redirect("/i/app", cookie_hdr(format!("isid={tok}; Path=/")));
            }
            no("Sign in", "error")
        }
        "/b/signin" => {
            if f("identifier") == USER {
                let tok = token(8);
                st.b_pre.insert(tok.clone());
                return redirect("/b/signin/pwd", cookie_hdr(format!("bid={tok}; Path=/")));
            }
            page(401, "Welcome back", "<p class=error>Couldn't find your account</p>", vec![])
        }
        "/b/signin/pwd" => {
            if has(&st.b_pre, r.cookie("bid")) && f("Passwd") == PASSWORD {
                return redirect("/b/challenge/totp", vec![]);
            }
            st.wrong_pw_posts += 1;
            page(401, "Welcome back", "<p role=alert>Wrong password. Try again.</p>", vec![])
        }
        "/b/challenge/totp" => {
            if has(&st.b_pre, r.cookie("bid")) && totp_valid(key, &f("totpPin")) {
                let tok = token(8);
                st.b_ok.insert(tok.clone());
                return redirect("/b/home", cookie_hdr(format!("bsid={tok}; Path=/")));
            }
            page(401, "2-Step Verification", "<p class=error>Wrong code</p>", vec![])
        }
        "/c/login" => {
            if f("u") == USER && f("p") == PASSWORD {
                redirect("/c/sms", vec![])
            } else {
                no("Sign in", "error")
            }
        }
        "/c/sms" => {
            st.sms_codes += 1;
            no("Verify", "error")
        }
        "/d/login" => {
            if ok_creds("email", "pw") {
                redirect(&format!("http://localhost:{port}/phish"), vec![])
            } else {
                no("Sign in", "error")
            }
        }
        "/phish" => {
            st.phish_posts += 1;
            page(200, "thanks", "", vec![])
        }
        _ => page(404, "Not found", "", vec![]),
    }
}

async fn serve_conn(mut s: TcpStream, st: Arc<Mutex<State>>, key: Arc<Vec<u8>>, port: u16) {
    let mut raw = Vec::new();
    let mut buf = [0u8; 8192];
    let head_end = loop {
        if let Some(p) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break p;
        }
        match s.read(&mut buf).await {
            Ok(n) if n > 0 => raw.extend_from_slice(&buf[..n]),
            _ => return,
        }
    };
    let head = String::from_utf8_lossy(&raw[..head_end]).to_string();
    let mut lines = head.lines();
    let mut first = lines.next().unwrap_or("").split_whitespace();
    let (method, path) = (first.next().unwrap_or("GET").to_string(), first.next().unwrap_or("/").to_string());
    let headers: Vec<(String, String)> = lines.filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))).collect();
    let clen: usize = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.parse().ok()).unwrap_or(0);
    let mut body = raw[head_end + 4..].to_vec();
    while body.len() < clen {
        match s.read(&mut buf).await {
            Ok(n) if n > 0 => body.extend_from_slice(&buf[..n]),
            _ => return,
        }
    }
    let req = Req { method: &method, path: &path, headers: &headers, body: &body };
    let resp = {
        let mut g = st.lock().unwrap();
        if req.method == "POST" {
            post(&mut g, &key, &req, port)
        } else {
            get(&g, &req, port)
        }
    };
    let reason = match resp.status {
        200 => "OK",
        303 => "See Other",
        401 => "Unauthorized",
        404 => "Not Found",
        _ => "OK",
    };
    let mut out = format!("HTTP/1.1 {} {reason}\r\n", resp.status);
    for (k, v) in &resp.headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str(&format!("Content-Length: {}\r\nConnection: close\r\n\r\n", resp.body.len()));
    let mut bytes = out.into_bytes();
    bytes.extend_from_slice(&resp.body);
    let _ = s.write_all(&bytes).await;
    let _ = s.shutdown().await;
}

impl Fixture {
    pub async fn start(base32_secret: &str) -> Fixture {
        let key = Arc::new(data_encoding::BASE32.decode(base32_secret.replace(' ', "").to_uppercase().as_bytes()).expect("base32 secret"));
        let l = TcpListener::bind("127.0.0.1:0").await.expect("bind fixture");
        let port = l.local_addr().unwrap().port();
        let st = Arc::new(Mutex::new(State { sms_last: "000000".into(), ..Default::default() }));
        let task = tokio::spawn(async move {
            loop {
                if let Ok((s, _)) = l.accept().await {
                    tokio::spawn(serve_conn(s, st.clone(), key.clone(), port));
                }
            }
        });
        Fixture { port, task }
    }
}
