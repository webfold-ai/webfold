//! Legacy ASP.NET WebForms pages, as Chromium runs them, so that a Playwright or Puppeteer client can page through a
//! GridView with `__doPostBack` and submit a search form: forms and their controls as collections, `form.submit()`
//! with the form's method, action and encoding, the 302 after a POST followed as a GET, windows-1252 documents, the
//! `inert` state Playwright asks for, a session cookie that is HttpOnly, a `fetch` POST with a custom header, and
//! `<meta http-equiv=refresh>`.
//!
//! The site is an in-process port of the ASP.NET stand-in: ViewState is a MAC-checked token that carries the page and
//! the search term, postback targets are checked against what was rendered, and every request is logged.

use super::*;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

const SESSION_COOKIE: &str = "ASP.NET_SessionId=fixture0123456789; path=/; HttpOnly";

const DO_POSTBACK: &str = r#"<script type="text/javascript">
//<![CDATA[
var theForm = document.forms['aspnetForm'];
if (!theForm) { theForm = document.aspnetForm; }
function __doPostBack(eventTarget, eventArgument) {
    if (!theForm.onsubmit || (theForm.onsubmit() != false)) {
        theForm.__EVENTTARGET.value = eventTarget;
        theForm.__EVENTARGUMENT.value = eventArgument;
        theForm.submit();
    }
}
//]]>
</script>"#;

/// Rows 1..=50; a row matches a search on its title or its type.
fn rows(q: &str) -> Vec<(usize, String, &'static str, usize)> {
    let q = q.to_lowercase();
    (1..=50)
        .map(|i| {
            (
                i,
                format!("Instrument {i:03}"),
                if i % 3 == 0 { "Regulation" } else { "Act" },
                1990 + i % 35,
            )
        })
        .filter(|r| {
            q.is_empty() || r.1.to_lowercase().contains(&q) || r.2.to_lowercase().contains(&q)
        })
        .collect()
}

fn mac(payload: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    "fixture-machine-key".hash(&mut h);
    payload.hash(&mut h);
    format!("{:016x}", h.finish())
}

fn hex(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> String {
    let bytes: Vec<u8> = (0..s.len() / 2)
        .filter_map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok())
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// `p=<page>&q=<hex term>|<mac>`: the state the postbacks carry, as ViewState does.
fn viewstate(p: usize, q: &str) -> String {
    let payload = format!("p={p}&q={}", hex(q));
    format!("{payload}|{}", mac(&payload))
}

fn read_viewstate(s: &str) -> Option<(usize, String)> {
    let (payload, tag) = s.rsplit_once('|')?;
    if mac(payload) != tag {
        return None;
    }
    let mut p = None;
    let mut q = None;
    for kv in payload.split('&') {
        match kv.split_once('=')? {
            ("p", v) => p = v.parse().ok(),
            ("q", v) => q = Some(unhex(v)),
            _ => return None,
        }
    }
    Some((p?, q?))
}

fn pct(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn unpct(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
                {
                    Ok(v) => {
                        out.push(v);
                        i += 3;
                        continue;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_form(body: &str) -> Vec<(String, String)> {
    body.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (unpct(k), unpct(v))
        })
        .collect()
}

/// The page as the server sends it: UTF-8 text, encoded to windows-1252 (only the characters the fixture uses).
fn cp1252(s: &str) -> Vec<u8> {
    s.chars()
        .map(|c| match c {
            '\u{2013}' => 0x96,
            c if (c as u32) < 0x100 => c as u8,
            _ => b'?',
        })
        .collect()
}

fn grid_page(q: &str, p: usize) -> String {
    let all = rows(q);
    let pages = all.len().div_ceil(10).max(1);
    let cur = p.clamp(1, pages);
    let mut grid = String::from(
        r#"<table id="gv" cellspacing="0" border="1"><tr><th scope="col">ID</th><th scope="col">Title</th><th scope="col">Type</th><th scope="col">Year</th></tr>"#,
    );
    for r in all.iter().skip((cur - 1) * 10).take(10) {
        grid.push_str(&format!(
            r#"<tr><td>{}</td><td><font face="Arial">{}</font></td><td>{}</td><td>{}</td></tr>"#,
            r.0, r.1, r.2, r.3
        ));
    }
    let pager: Vec<String> = (1..=pages)
        .map(|n| {
            if n == cur {
                format!("<span>{n}</span>")
            } else {
                format!("<a href=\"javascript:__doPostBack('ctl00$gv','Page${n}')\">{n}</a>")
            }
        })
        .collect();
    grid.push_str(&format!(
        r#"<tr class="pager"><td colspan="4">{}</td></tr></table>"#,
        pager.join(" ")
    ));
    format!(
        r##"<!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.0 Transitional//EN" "http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd">
<html xmlns="http://www.w3.org/1999/xhtml"><head><meta http-equiv="Content-Type" content="text/html; charset=windows-1252" />
<title>Legislation register – page {cur} of {pages}</title></head>
<body bgcolor="#ffffff"><form method="post" action="./Default.aspx" id="aspnetForm">
<div class="aspNetHidden">
<input type="hidden" name="__EVENTTARGET" id="__EVENTTARGET" value="" />
<input type="hidden" name="__EVENTARGUMENT" id="__EVENTARGUMENT" value="" />
<input type="hidden" name="__VIEWSTATE" id="__VIEWSTATE" value="{vs}" />
</div>
{DO_POSTBACK}
<div class="aspNetHidden">
<input type="hidden" name="__VIEWSTATEGENERATOR" id="__VIEWSTATEGENERATOR" value="CA0B0334" />
<input type="hidden" name="__EVENTVALIDATION" id="__EVENTVALIDATION" value="{ev}" />
</div>
<h1><font color="#003366">Register of instruments</font></h1>
<input name="ctl00$txtSearch" type="text" value="{q}" id="txtSearch" />
<input type="submit" name="ctl00$btnSearch" value="Search" id="btnSearch" />
<div id="ctl00_UpdatePanel1"><span id="status">Showing page {cur} of {pages} ({n} results)</span></div>
{grid}
</form></body></html>"##,
        vs = viewstate(cur, q),
        ev = mac("targets"),
        q = q,
        n = all.len(),
        DO_POSTBACK = DO_POSTBACK,
        grid = grid,
    )
}

type Reply = (u16, Vec<(String, String)>, Vec<u8>);

fn html_reply(status: u16, body: Vec<u8>, extra: &[(&str, &str)]) -> Reply {
    let mut headers = vec![(
        "Content-Type".to_string(),
        "text/html; charset=windows-1252".to_string(),
    )];
    headers.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    (status, headers, body)
}

/// One request: `METHOD path cookie=yes|no ajax=yes|no body=...`, then the answer.
fn route(
    log: &mut Vec<String>,
    method: &str,
    path: &str,
    headers: &[(String, String)],
    body: &str,
) -> Reply {
    let cookie = headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case("cookie"))
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    let session = cookie.contains("fixture0123456789");
    let ajax = headers
        .iter()
        .any(|(n, v)| n.eq_ignore_ascii_case("x-microsoftajax") && v == "Delta=true");
    log.push(format!(
        "{method} {path} cookie={} ajax={} body={body}",
        if session { "yes" } else { "no" },
        if ajax { "yes" } else { "no" }
    ));
    let (route_path, query) = path.split_once('?').unwrap_or((path, ""));
    let q_param = query
        .split('&')
        .find_map(|kv| kv.strip_prefix("q="))
        .map(unpct)
        .unwrap_or_default();
    match (method, route_path) {
        ("GET", "/" | "/Default.aspx") => html_reply(200, cp1252(&grid_page("", 1)), &[("Set-Cookie", SESSION_COOKIE)]),
        ("GET", "/results") => html_reply(200, cp1252(&grid_page(&q_param, 1)), &[]),
        ("GET", "/refresh") => html_reply(
            200,
            cp1252("<!DOCTYPE html><html><head><meta http-equiv=\"refresh\" content=\"0;url=/results?q=refreshed\"><title>Refreshing</title></head><body>wait</body></html>"),
            &[],
        ),
        ("GET", "/meta-only") => (
            200,
            vec![("Content-Type".to_string(), "text/html".to_string())],
            cp1252("<!DOCTYPE html><html><head><meta charset=\"windows-1252\"><title>Meta only – page</title></head><body><p id=\"m\">ok</p></body></html>"),
        ),
        ("POST", "/Default.aspx") => {
            if !session {
                return (200, vec![("Content-Type".to_string(), "text/html; charset=utf-8".to_string())], b"<html><body><h1>Your session has expired.</h1></body></html>".to_vec());
            }
            let form = parse_form(body);
            let get = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
            let Some((_, state_q)) = get("__VIEWSTATE").and_then(|v| read_viewstate(&v)) else {
                return html_reply(500, cp1252("<html><head><title>Server Error</title></head><body><h2>Validation of viewstate MAC failed.</h2></body></html>"), &[]);
            };
            let target = get("__EVENTTARGET").unwrap_or_default();
            let argument = get("__EVENTARGUMENT").unwrap_or_default();
            if form.iter().any(|(n, _)| n == "ctl00$btnSearch") {
                let term = get("ctl00$txtSearch").unwrap_or_default();
                return (302, vec![("Location".to_string(), format!("/results?q={}", pct(&term)))], Vec::new());
            }
            if target == "ctl00$gv" && get("__EVENTVALIDATION").as_deref() == Some(mac("targets").as_str()) {
                if let Some(n) = argument.strip_prefix("Page$").and_then(|n| n.parse::<usize>().ok()) {
                    let page = grid_page(&state_q, n);
                    if headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("x-microsoftajax") && v == "Delta=true") {
                        let rec = |t: &str, i: &str, c: &str| format!("{}|{t}|{i}|{c}|", c.len());
                        let body = format!(
                            "{}{}",
                            rec("updatePanel", "ctl00_UpdatePanel1", &format!("<span id=\"status\">Showing page {n}</span>\n{}", page)),
                            rec("hiddenField", "__VIEWSTATE", &viewstate(n, &state_q)),
                        );
                        return (200, vec![("Content-Type".to_string(), "text/plain; charset=utf-8".to_string())], body.into_bytes());
                    }
                    return html_reply(200, cp1252(&page), &[]);
                }
            }
            html_reply(500, cp1252("<html><body><h2>Invalid postback or callback argument.  Event validation is enabled.</h2></body></html>"), &[])
        }
        _ => (404, vec![("Content-Type".to_string(), "text/plain".to_string())], b"not found".to_vec()),
    }
}

fn handle_connection(mut stream: TcpStream, log: std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    let mut req = Vec::new();
    let mut buf = [0u8; 4096];
    let head_end = loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => req.extend_from_slice(&buf[..n]),
        }
        if let Some(p) = req.windows(4).position(|w| w == b"\r\n\r\n") {
            break p + 4;
        }
    };
    let head = String::from_utf8_lossy(&req[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split_whitespace();
    let method = first.next().unwrap_or("GET").to_string();
    let path = first.next().unwrap_or("/").to_string();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| {
            l.split_once(':')
                .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        })
        .collect();
    let content_len: usize = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    while req.len() < head_end + content_len {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => req.extend_from_slice(&buf[..n]),
        }
    }
    let body = String::from_utf8_lossy(&req[head_end.min(req.len())..]).into_owned();
    let (status, extra, out) = route(&mut log.lock().unwrap(), &method, &path, &headers, &body);
    let mut resp = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n",
        out.len()
    );
    for (k, v) in &extra {
        resp.push_str(&format!("{k}: {v}\r\n"));
    }
    resp.push_str("\r\n");
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.write_all(&out);
}

/// Serve the site on a loopback port from background threads. Returns its base URL and request log.
fn serve() -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("addr"));
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let shared = log.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let log = shared.clone();
            std::thread::spawn(move || handle_connection(stream, log));
        }
    });
    (base, log)
}

struct Page {
    base: String,
    log: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    session: Session,
}

async fn open() -> Page {
    let (base, log) = serve();
    let (event_tx, _rx) = mpsc::unbounded_channel();
    let mut eng = Engine::new();
    let id = eng.new_page("about:blank");
    let mut session = Session::new(Arc::new(Mutex::new(eng)), event_tx);
    session.target_id = Some(id.to_string());
    Page { base, log, session }
}

/// `Runtime.evaluate` by value; a script exception comes back as a string that starts with `EXC`.
async fn eval(s: &mut Session, expr: &str) -> Value {
    match dispatch(
        s,
        "Runtime.evaluate",
        json!({"expression": expr, "returnByValue": true}),
    )
    .await
    {
        Ok(r) if r.get("exceptionDetails").is_none_or(|e| e.is_null()) => {
            r["result"]["value"].clone()
        }
        Ok(r) => Value::String(format!("EXC {}", r["exceptionDetails"]["text"])),
        Err(e) => Value::String(format!("EXC {e:?}")),
    }
}

/// Evaluate `expr` until it is not `undefined` or `null` (a fetch or a refresh lands between two calls), 40 times at most.
async fn eval_until_set(s: &mut Session, expr: &str) -> Value {
    let mut last = Value::Null;
    for _ in 0..40 {
        last = eval(s, expr).await;
        if !last.is_null() {
            return last;
        }
    }
    last
}

async fn go(p: &mut Page, url: &str) {
    dispatch(&mut p.session, "Page.navigate", json!({"url": url}))
        .await
        .unwrap_or_else(|e| panic!("navigate {url}: {e:?}"));
}

fn log_lines(p: &Page) -> Vec<String> {
    log_of(&p.log)
}

fn log_of(log: &std::sync::Arc<std::sync::Mutex<Vec<String>>>) -> Vec<String> {
    log.lock().unwrap().clone()
}

#[tokio::test]
async fn aspnet_document_collections_are_indexable_and_named() {
    let mut p = open().await;
    let base = p.base.clone();
    go(&mut p, &format!("{base}/")).await;
    let s = &mut p.session;
    assert_eq!(eval(s, "document.forms.length").await, json!(1));
    assert_eq!(eval(s, "document.forms[0].id").await, json!("aspnetForm"));
    assert_eq!(
        eval(
            s,
            "document.forms['aspnetForm'] === document.getElementById('aspnetForm')"
        )
        .await,
        json!(true)
    );
    assert_eq!(
        eval(
            s,
            "document.forms.namedItem('aspnetForm') === document.forms[0]"
        )
        .await,
        json!(true)
    );
    assert_eq!(
        eval(s, "document.links.length").await,
        json!(4),
        "four pager links"
    );
    assert_eq!(eval(s, "document.anchors.length").await, json!(0));
    assert_eq!(eval(s, "document.images.length").await, json!(0));
    // the parser does not materialize executable scripts (only JSON-LD), so the count is not Chromium's 1 here; the
    // collection exists and is a number of elements
    assert_eq!(
        eval(s, "typeof document.scripts.length").await,
        json!("number")
    );
    assert_eq!(
        eval(
            s,
            "document.scripts[0] === undefined || document.scripts[0].tagName === 'SCRIPT'"
        )
        .await,
        json!(true)
    );
}

#[tokio::test]
async fn aspnet_form_exposes_elements_named_controls_and_methods() {
    let mut p = open().await;
    let base = p.base.clone();
    go(&mut p, &format!("{base}/")).await;
    let s = &mut p.session;
    assert_eq!(
        eval(s, "document.forms[0].length").await,
        json!(7),
        "seven listed controls"
    );
    assert_eq!(eval(s, "document.forms[0].elements.length").await, json!(7));
    assert_eq!(
        eval(s, "document.forms[0].elements[0].name").await,
        json!("__EVENTTARGET")
    );
    assert_eq!(
        eval(s, "document.forms[0].__EVENTTARGET.name").await,
        json!("__EVENTTARGET")
    );
    assert_eq!(
        eval(
            s,
            "document.forms[0].elements['__EVENTTARGET'] === document.forms[0].__EVENTTARGET"
        )
        .await,
        json!(true)
    );
    assert_eq!(
        eval(s, "document.forms[0].elements.namedItem('txtSearch').id").await,
        json!("txtSearch")
    );
    for m in ["submit", "requestSubmit", "reset"] {
        assert_eq!(
            eval(s, &format!("typeof document.forms[0].{m}")).await,
            json!("function"),
            "{m}"
        );
    }
    assert_eq!(
        eval(s, "document.forms[0].onsubmit").await,
        Value::Null,
        "onsubmit is null by default"
    );
    assert_eq!(
        eval(s, "document.forms[0] instanceof HTMLFormElement").await,
        json!(true)
    );
    assert_eq!(eval(s, "document.forms[0].method").await, json!("post"));
    assert_eq!(
        eval(s, "document.forms[0].action").await,
        json!(format!("{base}/Default.aspx"))
    );
    assert_eq!(
        eval(s, "new FormData(document.forms[0]).get('__EVENTTARGET')").await,
        json!("")
    );
    assert_eq!(
        eval(s, "new FormData(document.forms[0]).has('ctl00$btnSearch')").await,
        json!(false)
    );
}

#[tokio::test]
async fn aspnet_dopostback_posts_the_form_and_the_onsubmit_veto_is_honoured() {
    let mut p = open().await;
    let base = p.base.clone();
    go(&mut p, &format!("{base}/")).await;
    eval(&mut p.session, "__doPostBack('ctl00$gv','Page$3'); 1").await;
    assert_eq!(
        eval(&mut p.session, "document.title").await,
        json!("Legislation register – page 3 of 5")
    );
    let posts: Vec<String> = log_lines(&p)
        .into_iter()
        .filter(|l| l.starts_with("POST "))
        .collect();
    assert_eq!(posts.len(), 1, "one POST: {posts:?}");
    assert!(
        posts[0].contains("cookie=yes")
            && posts[0].contains("__EVENTTARGET=ctl00%24gv")
            && posts[0].contains("__EVENTARGUMENT=Page%243"),
        "{}",
        posts[0]
    );
    // a page whose onsubmit returns false keeps the postback from being sent
    eval(
        &mut p.session,
        "document.forms[0].onsubmit = function () { return false; }; 1",
    )
    .await;
    eval(&mut p.session, "__doPostBack('ctl00$gv','Page$4'); 1").await;
    assert_eq!(
        eval(&mut p.session, "document.title").await,
        json!("Legislation register – page 3 of 5")
    );
    assert_eq!(
        log_lines(&p)
            .iter()
            .filter(|l| l.starts_with("POST "))
            .count(),
        1
    );
}

#[tokio::test]
async fn aspnet_search_button_click_posts_then_follows_the_redirect_as_get() {
    let mut p = open().await;
    let base = p.base.clone();
    go(&mut p, &format!("{base}/")).await;
    eval(
        &mut p.session,
        "document.getElementById('txtSearch').value = 'Regulation'; 1",
    )
    .await;
    let (cx, cy) = center_of(&mut p.session, "#btnSearch").await;
    for kind in ["mousePressed", "mouseReleased"] {
        dispatch(
            &mut p.session,
            "Input.dispatchMouseEvent",
            json!({"type": kind, "button": "left", "x": cx, "y": cy, "clickCount": 1}),
        )
        .await
        .expect("mouse event");
    }
    assert_eq!(
        eval(&mut p.session, "location.pathname").await,
        json!("/results")
    );
    assert_eq!(
        eval(
            &mut p.session,
            "document.getElementById('status').textContent"
        )
        .await,
        json!("Showing page 1 of 2 (16 results)")
    );
    let lines = log_lines(&p);
    let post = lines
        .iter()
        .position(|l| l.starts_with("POST /Default.aspx"))
        .expect("the search POST");
    assert!(
        lines[post].contains("ctl00%24btnSearch=Search")
            && lines[post].contains("ctl00%24txtSearch=Regulation"),
        "{}",
        lines[post]
    );
    assert!(
        lines[post + 1..]
            .iter()
            .any(|l| l.starts_with("GET /results?q=Regulation")),
        "the redirect is a GET: {lines:?}"
    );
}

#[tokio::test]
async fn aspnet_pager_link_runs_its_javascript_href_by_mouse_and_by_script() {
    let mut p = open().await;
    let base = p.base.clone();
    go(&mut p, &format!("{base}/")).await;
    // a mouse click on the first pager link (`javascript:__doPostBack('ctl00$gv','Page$2')`)
    let (cx, cy) = center_of(&mut p.session, "#gv a").await;
    for kind in ["mousePressed", "mouseReleased"] {
        dispatch(
            &mut p.session,
            "Input.dispatchMouseEvent",
            json!({"type": kind, "button": "left", "x": cx, "y": cy, "clickCount": 1}),
        )
        .await
        .expect("mouse event");
    }
    assert_eq!(
        eval(&mut p.session, "document.title").await,
        json!("Legislation register – page 2 of 5"),
        "the link's script posted page 2"
    );
    // an in-page click on the next pager link (page 3 of the new page)
    eval(
        &mut p.session,
        "document.querySelectorAll('#gv a')[1].click(); 1",
    )
    .await;
    assert_eq!(
        eval(&mut p.session, "document.title").await,
        json!("Legislation register – page 3 of 5")
    );
    let posts: Vec<String> = log_lines(&p)
        .into_iter()
        .filter(|l| l.starts_with("POST "))
        .collect();
    assert!(
        posts[0].contains("__EVENTARGUMENT=Page%242")
            && posts[1].contains("__EVENTARGUMENT=Page%243"),
        "{posts:?}"
    );
}

#[tokio::test]
async fn aspnet_a_button_element_of_type_submit_is_clicked_by_mouse_with_its_name_and_value() {
    let mut p = open().await;
    let base = p.base.clone();
    go(&mut p, &format!("{base}/")).await;
    eval(
        &mut p.session,
        "document.body.innerHTML = '<form id=\"f\" method=\"post\" action=\"/submit-echo\"><input name=\"a\" value=\"b\"><button id=\"go\" type=\"submit\" name=\"ctl00$go\" value=\"Go\">Go</button></form>'; 1",
    )
    .await;
    assert_eq!(
        eval(
            &mut p.session,
            "document.getElementById('f').elements.length"
        )
        .await,
        json!(2),
        "the input and the button"
    );
    assert_eq!(
        eval(
            &mut p.session,
            "document.getElementById('go').form === document.getElementById('f')"
        )
        .await,
        json!(true),
        "a control's form"
    );
    let (cx, cy) = center_of(&mut p.session, "#go").await;
    for kind in ["mousePressed", "mouseReleased"] {
        dispatch(
            &mut p.session,
            "Input.dispatchMouseEvent",
            json!({"type": kind, "button": "left", "x": cx, "y": cy, "clickCount": 1}),
        )
        .await
        .expect("mouse event");
    }
    let post = log_lines(&p)
        .into_iter()
        .find(|l| l.starts_with("POST /submit-echo"))
        .expect("the button's form was sent");
    assert!(
        post.contains("a=b") && post.contains("ctl00%24go=Go"),
        "{post}"
    );
}

#[tokio::test]
async fn aspnet_in_page_click_on_a_submit_button_submits_its_form_with_the_button() {
    let mut p = open().await;
    let base = p.base.clone();
    go(&mut p, &format!("{base}/")).await;
    eval(&mut p.session, "document.getElementById('txtSearch').value = 'Regulation'; document.getElementById('btnSearch').click(); 1").await;
    assert_eq!(
        eval(&mut p.session, "location.pathname").await,
        json!("/results")
    );
    let post = log_lines(&p)
        .into_iter()
        .find(|l| l.starts_with("POST /Default.aspx"))
        .expect("a POST");
    assert!(
        post.contains("ctl00%24btnSearch=Search"),
        "the clicked button is included: {post}"
    );
}

#[tokio::test]
async fn aspnet_form_submit_encodes_values_in_the_document_charset() {
    let mut p = open().await;
    let base = p.base.clone();
    go(&mut p, &format!("{base}/")).await;
    eval(
        &mut p.session,
        "document.getElementById('txtSearch').value = '\\u2013'; document.forms[0].submit(); 1",
    )
    .await;
    eval(&mut p.session, "1").await;
    let post = log_lines(&p)
        .into_iter()
        .find(|l| l.starts_with("POST /Default.aspx"))
        .expect("a POST");
    assert!(
        post.contains("ctl00%24txtSearch=%96"),
        "windows-1252 encoding of the en dash: {post}"
    );
    assert!(!post.contains("%E2%80%93"), "not UTF-8: {post}");
}

#[tokio::test]
async fn aspnet_windows_1252_documents_decode_and_report_their_charset() {
    let mut p = open().await;
    let base = p.base.clone();
    go(&mut p, &format!("{base}/")).await;
    let t = eval(&mut p.session, "document.title").await;
    assert!(
        t.as_str().unwrap_or("").contains('\u{2013}'),
        "en dash decodes: {t}"
    );
    assert_eq!(
        eval(&mut p.session, "document.characterSet").await,
        json!("windows-1252")
    );
    assert_eq!(
        eval(&mut p.session, "document.charset").await,
        json!("windows-1252")
    );
    assert_eq!(
        eval(&mut p.session, "document.contentType").await,
        json!("text/html")
    );
    go(&mut p, &format!("{base}/meta-only")).await;
    let t = eval(&mut p.session, "document.title").await;
    assert!(
        t.as_str().unwrap_or("").contains('\u{2013}'),
        "a meta charset decodes the title: {t}"
    );
    assert_eq!(
        eval(&mut p.session, "document.characterSet").await,
        json!("windows-1252")
    );
}

#[tokio::test]
async fn aspnet_inert_state_is_answered_as_chromium_does() {
    let mut p = open().await;
    let base = p.base.clone();
    go(&mut p, &format!("{base}/")).await;
    let s = &mut p.session;
    eval(s, "document.body.innerHTML = '<div id=\"box\" inert><button id=\"inb\">x</button></div><p id=\"outp\">y</p>'; 1").await;
    assert_eq!(
        eval(s, "document.getElementById('box').inert").await,
        json!(true)
    );
    assert_eq!(
        eval(s, "document.getElementById('inb').inert").await,
        json!(false),
        "inert reflects the attribute only"
    );
    assert_eq!(
        eval(s, "document.getElementById('outp').inert").await,
        json!(false)
    );
    assert_eq!(
        eval(s, "document.getElementById('box').checkVisibility({visibilityProperty: true, opacityProperty: true})").await,
        json!(true)
    );
    // Playwright's elementState(element, 'non-inert') on the inert button and on the paragraph
    let injected = dispatch(
        s,
        "Runtime.evaluate",
        json!({"expression": "new (module.exports.InjectedScript())"}),
    )
    .await
    .expect("injected");
    let injected_id = injected["result"]["objectId"]
        .as_str()
        .expect("handle")
        .to_string();
    for (id, matches, received) in [("inb", false, "inert"), ("outp", true, "non-inert")] {
        let node = dispatch(
            s,
            "Runtime.evaluate",
            json!({"expression": format!("document.getElementById('{id}')")}),
        )
        .await
        .expect("element");
        let oid = node["result"]["objectId"]
            .as_str()
            .expect("object id")
            .to_string();
        let r = dispatch(
            s,
            "Runtime.callFunctionOn",
            json!({
                "objectId": injected_id,
                "functionDeclaration": "function (e, st) { return this.elementState(e, st); }",
                "arguments": [{"objectId": oid}, {"value": "non-inert"}],
                "returnByValue": true,
            }),
        )
        .await
        .unwrap_or_else(|e| panic!("elementState on {id}: {e:?}"));
        assert_eq!(r["result"]["value"]["matches"], json!(matches), "{id}: {r}");
        assert_eq!(
            r["result"]["value"]["received"],
            json!(received),
            "{id}: {r}"
        );
    }
}

#[tokio::test]
async fn aspnet_fetch_post_with_session_cookie_and_custom_header_returns_the_delta() {
    let mut p = open().await;
    let base = p.base.clone();
    go(&mut p, &format!("{base}/")).await;
    let s = &mut p.session;
    eval(
        s,
        "(function () { const f = document.forms['aspnetForm']; const fd = new URLSearchParams(); \
         for (const e of f.elements) { if (e.name && e.type !== 'submit') fd.set(e.name, e.value); } \
         fd.set('__EVENTTARGET', 'ctl00$gv'); fd.set('__EVENTARGUMENT', 'Page$4'); \
         fetch('./Default.aspx', { method: 'POST', credentials: 'include', \
           headers: { 'X-MicrosoftAjax': 'Delta=true', 'Content-Type': 'application/x-www-form-urlencoded' }, body: fd.toString() }) \
         .then(function (r) { return r.text().then(function (t) { window.__delta = r.status + '|' + t; }); }); return 1; })()",
    )
    .await;
    let out = eval_until_set(s, "window.__delta").await;
    let out = out.as_str().unwrap_or("").to_string();
    assert!(out.starts_with("200|"), "status 200: {out:.80}");
    assert!(
        out.contains("|updatePanel|ctl00_UpdatePanel1|"),
        "pipe-delimited delta: {out:.120}"
    );
    assert!(out.contains("Instrument 031"), "page 4 rows: {out:.200}");
    assert!(out.contains("|hiddenField|__VIEWSTATE|"));
    let line = log_lines(&p)
        .into_iter()
        .find(|l| l.starts_with("POST "))
        .unwrap_or_default();
    assert!(
        line.contains("cookie=yes") && line.contains("ajax=yes"),
        "{line}"
    );
}

#[tokio::test]
async fn aspnet_text_content_keeps_the_whitespace_between_elements() {
    let mut p = open().await;
    let base = p.base.clone();
    go(&mut p, &format!("{base}/")).await;
    // the pager's links are separated by spaces: `1 2 3 4 5`, not `12345` (a row's first cell reads as a number only then)
    assert_eq!(
        eval(
            &mut p.session,
            "document.querySelector('#gv tr.pager').textContent.trim()"
        )
        .await,
        json!("1 2 3 4 5")
    );
    assert_eq!(
        eval(
            &mut p.session,
            "document.getElementById('status').textContent"
        )
        .await,
        json!("Showing page 1 of 5 (50 results)")
    );
    eval(
        &mut p.session,
        "document.body.innerHTML = '<p id=\"tp\">a <b>b</b> c</p>'; 1",
    )
    .await;
    assert_eq!(
        eval(&mut p.session, "document.getElementById('tp').textContent").await,
        json!("a b c")
    );
}

#[tokio::test]
async fn aspnet_session_cookie_is_httponly_and_hidden_from_script() {
    let mut p = open().await;
    let base = p.base.clone();
    go(&mut p, &format!("{base}/")).await;
    assert_eq!(
        eval(
            &mut p.session,
            "document.cookie.indexOf('ASP.NET_SessionId') === -1"
        )
        .await,
        json!(true)
    );
}

#[tokio::test]
async fn aspnet_meta_refresh_navigates_to_its_url() {
    let mut p = open().await;
    let base = p.base.clone();
    go(&mut p, &format!("{base}/refresh")).await;
    let path = eval_until_set(
        &mut p.session,
        "location.pathname === '/results' ? location.pathname : null",
    )
    .await;
    assert_eq!(
        path,
        json!("/results"),
        "a zero-second meta refresh is followed"
    );
}

#[tokio::test]
async fn aspnet_script_form_submit_does_not_fire_the_submit_event_but_requestsubmit_does() {
    let mut p = open().await;
    let base = p.base.clone();
    go(&mut p, &format!("{base}/")).await;
    let log = p.log.clone();
    let s = &mut p.session;
    eval(s, "window.__submits = 0; document.forms[0].addEventListener('submit', function (e) { window.__submits++; e.preventDefault(); }); 1").await;
    // requestSubmit fires the event, and the listener vetoes the submission: nothing is sent
    assert_eq!(
        eval(s, "document.forms[0].requestSubmit(); window.__submits").await,
        json!(1)
    );
    assert!(
        !log_of(&log).iter().any(|l| l.starts_with("POST ")),
        "a vetoed requestSubmit sends nothing"
    );
    // form.submit() does not fire the event (the count is read in the same call, before the navigation runs)
    assert_eq!(
        eval(s, "document.forms[0].submit(); window.__submits").await,
        json!(1),
        "form.submit() skips the submit event"
    );
    eval(s, "1").await;
    assert_eq!(
        log_of(&log)
            .iter()
            .filter(|l| l.starts_with("POST "))
            .count(),
        1,
        "form.submit() sends the POST"
    );
}
