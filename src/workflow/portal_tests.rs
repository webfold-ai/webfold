//! Workflow actions against a small Web Forms-style portal served from loopback: form values, auto-postback, pager windows,
//! an expiring session, partial captures. The portal keeps per-session state and refuses a postback its page did not offer,
//! as ASP.NET's event validation does.

use super::*;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;

struct Sess {
    count: usize,
    grp: String,
    page: usize,
}

const PAGE: usize = 4;
const WINDOW: usize = 3;

fn items(grp: &str) -> Vec<usize> {
    (1..=40).filter(|i| grp.is_empty() || i % 2 == 0).collect()
}

fn pager_html(page: usize, pages: usize) -> String {
    let ws = (page / WINDOW) * WINDOW;
    let mut out = String::new();
    let link = |n: usize, text: String| {
        format!("<a href=\"javascript:__doPostBack('gv','Page${n}')\">{text}</a> ")
    };
    if ws > 0 {
        out += &link(ws, "...".to_string());
    }
    for k in ws..(ws + WINDOW).min(pages) {
        if k == page {
            out += &format!("<span>{}</span> ", k + 1);
        } else {
            out += &link(k + 1, (k + 1).to_string());
        }
    }
    if ws + WINDOW < pages {
        out += &link(ws + WINDOW + 1, "...".to_string());
    }
    out
}

fn render(s: &Sess, banner: &str) -> String {
    let all = items(&s.grp);
    let pages = all.len().div_ceil(PAGE);
    let rows: String = all
        .iter()
        .skip(s.page * PAGE)
        .take(PAGE)
        .map(|i| format!("<li>ITEM-{i:03}</li>"))
        .collect();
    let sel = |v: &str| {
        if s.grp == v {
            " selected=\"selected\""
        } else {
            ""
        }
    };
    format!(
        "<html><body><form method=\"post\" action=\"./Register.aspx\" id=\"aspnetForm\">\
         <input type=\"hidden\" name=\"__EVENTTARGET\" id=\"__EVENTTARGET\" value=\"\">\
         <input type=\"hidden\" name=\"__EVENTARGUMENT\" id=\"__EVENTARGUMENT\" value=\"\">\
         <input type=\"hidden\" name=\"__VIEWSTATE\" value=\"vs\">\
         <div>{banner}</div><h1>Register</h1>\
         <select name=\"grp\" id=\"grp\" onchange=\"javascript:setTimeout('__doPostBack(\\'grp\\',\\'\\')', 0)\">\
         <option value=\"\"{}>All</option><option value=\"a\"{}>Even</option></select>\
         <input type=\"submit\" name=\"go\" value=\"Search\" id=\"go\">\
         <p>Results: {} records (page {} of {pages})</p><ul>{rows}</ul><div>{}</div>\
         </form></body></html>",
        sel(""),
        sel("a"),
        all.len(),
        s.page + 1,
        pager_html(s.page, pages)
    )
}

/// A portal whose sessions expire after `expire_after` requests. Returns its base URL and the list of served requests.
fn portal(expire_after: usize) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind portal");
    let base = format!("http://{}", listener.local_addr().expect("portal address"));
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let served = log.clone();
    thread::spawn(move || {
        let mut sessions: HashMap<String, Sess> = HashMap::new();
        let mut next = 0;
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut request = Vec::new();
            let mut chunk = [0_u8; 2048];
            let mut head_end = None;
            while head_end.is_none() {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => request.extend_from_slice(&chunk[..n]),
                }
                head_end = request.windows(4).position(|w| w == b"\r\n\r\n");
            }
            let Some(he) = head_end else { continue };
            let head = String::from_utf8_lossy(&request[..he]).to_string();
            let want: usize = head
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().parse().unwrap_or(0))
                })
                .unwrap_or(0);
            while request.len() < he + 4 + want {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => request.extend_from_slice(&chunk[..n]),
                }
            }
            let body = String::from_utf8_lossy(&request[he + 4..]).to_string();
            let line = head.lines().next().unwrap_or("").to_string();
            let post = line.starts_with("POST");
            let sid = head.lines().find_map(|l| {
                l.to_ascii_lowercase()
                    .starts_with("cookie:")
                    .then(|| {
                        l.split("sid=")
                            .nth(1)
                            .map(|v| v.split(';').next().unwrap_or("").trim().to_string())
                    })
                    .flatten()
            });
            let mut set_cookie = String::new();
            let mut fresh = |sessions: &mut HashMap<String, Sess>, next: &mut usize| {
                *next += 1;
                let id = format!("s{next}");
                sessions.insert(
                    id.clone(),
                    Sess {
                        count: 0,
                        grp: String::new(),
                        page: 0,
                    },
                );
                id
            };
            let mut expired = false;
            let id = match sid.filter(|s| sessions.contains_key(s)) {
                Some(id) => {
                    let s = sessions.get_mut(&id).expect("session");
                    s.count += 1;
                    if s.count > expire_after {
                        sessions.remove(&id);
                        expired = true;
                        None
                    } else {
                        Some(id)
                    }
                }
                None => None,
            };
            let id = match id {
                Some(id) => id,
                None => {
                    let had_cookie = head.to_ascii_lowercase().contains("cookie: sid=");
                    expired = expired || had_cookie;
                    let id = fresh(&mut sessions, &mut next);
                    set_cookie = format!("Set-Cookie: sid={id}; path=/\r\n");
                    id
                }
            };
            served
                .lock()
                .expect("log")
                .push(format!("{line} expired={expired}"));
            let (status, location, page) = if expired && post {
                ("302 Found", Some("/?expired=1".to_string()), String::new())
            } else if expired {
                let s = &sessions[&id];
                (
                    "200 OK",
                    None,
                    render(s, "Your session has timed out; your search was reset."),
                )
            } else if post {
                let s = sessions.get_mut(&id).expect("session");
                let field = |k: &str| {
                    body.split('&')
                        .find_map(|p| p.strip_prefix(&format!("{k}=")))
                        .map(|v| v.replace("%24", "$"))
                        .unwrap_or_default()
                };
                let target = field("__EVENTTARGET");
                let arg = field("__EVENTARGUMENT");
                let pages = items(&s.grp).len().div_ceil(PAGE);
                let shown_ok = |n: usize| {
                    let ws = (s.page / WINDOW) * WINDOW;
                    (n >= 1 && n <= pages && n != s.page + 1)
                        && ((ws..(ws + WINDOW).min(pages)).contains(&(n - 1))
                            || n == ws
                            || n == ws + WINDOW + 1)
                };
                if target == "grp" {
                    s.grp = field("grp");
                    s.page = 0;
                    ("200 OK", None, String::new())
                } else if target == "gv" {
                    match arg
                        .strip_prefix("Page$")
                        .and_then(|n| n.parse::<usize>().ok())
                    {
                        Some(n) if shown_ok(n) => {
                            s.page = n - 1;
                            ("200 OK", None, String::new())
                        }
                        _ => (
                            "500 Internal Server Error",
                            None,
                            "<h1>Invalid postback or callback argument</h1>".to_string(),
                        ),
                    }
                } else if body.contains("go=Search") {
                    s.page = 0;
                    ("200 OK", None, String::new())
                } else {
                    (
                        "500 Internal Server Error",
                        None,
                        "<h1>Unknown event</h1>".to_string(),
                    )
                }
            } else {
                ("200 OK", None, String::new())
            };
            let page = if page.is_empty() && status == "200 OK" {
                render(&sessions[&id], "")
            } else {
                page
            };
            let mut response =
                format!("HTTP/1.1 {status}\r\n{set_cookie}Content-Type: text/html\r\n");
            if let Some(l) = location {
                response += &format!("Location: {l}\r\n");
            }
            response += &format!(
                "Content-Length: {}\r\nConnection: close\r\n\r\n{page}",
                page.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    (base, log)
}

fn texts(result: &JsonValue) -> String {
    result["captures"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|c| c["markdown"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn item_ids(text: &str) -> Vec<usize> {
    text.match_indices("ITEM-")
        .filter_map(|(i, _)| text[i + 5..i + 8].parse().ok())
        .collect()
}

fn spec(base: &str, with_session: bool) -> JsonValue {
    let setup = json!([{"action": "select", "selector": "#grp", "value": "a"}]);
    let mut s = json!({
        "url": format!("{base}/"),
        "pager": {"selector": "a[href*='Page$']", "number": "Page\\$(\\d+)", "at": "(page {n} of"},
        "steps": [
            {"action": "select", "selector": "#grp", "value": "a"},
            {"action": "paginate", "steps": [{"action": "content"}]}
        ]
    });
    if with_session {
        s["session"] = json!({
            "expired": {"text": "timed out", "url": "expired=1"},
            "recover": [{"action": "goto", "url": format!("{base}/")}, setup[0].clone()]
        });
    }
    s
}

#[test]
fn a_filtered_list_is_read_page_by_page_through_the_pager_windows() {
    let (base, _) = portal(1000);
    let result = run(&spec(&base, false)).expect("workflow runs");
    assert_eq!(result["status"], "ok", "{result}");
    let ids = item_ids(&texts(&result));
    let want: Vec<usize> = (1..=40).filter(|i| i % 2 == 0).collect();
    assert_eq!(ids, want, "each even item once, in order, nothing else");
}

#[test]
fn an_expired_session_is_re_established_and_the_walk_resumes_without_gaps_or_repeats() {
    let (base, log) = portal(3);
    let result = run(&spec(&base, true)).expect("workflow runs");
    assert_eq!(result["status"], "ok", "{result}");
    let ids = item_ids(&texts(&result));
    let want: Vec<usize> = (1..=40).filter(|i| i % 2 == 0).collect();
    assert_eq!(ids, want, "{result}");
    assert!(
        result["recoveries"].as_u64().unwrap_or(0) >= 1,
        "the session expired and was re-established: {result}"
    );
    assert!(
        log.lock()
            .expect("log")
            .iter()
            .any(|l| l.ends_with("expired=true")),
        "the portal really expired a session"
    );
}

#[test]
fn without_session_rules_an_expired_session_is_not_noticed_by_the_walk() {
    // the contrast: the same portal, no `session` in the spec: the walk does not know and reads what the expired page shows
    let (base, _) = portal(4);
    let result = run(&spec(&base, false));
    let ids = result
        .as_ref()
        .map(|r| item_ids(&texts(r)))
        .unwrap_or_default();
    let want: Vec<usize> = (1..=40).filter(|i| i % 2 == 0).collect();
    assert_ne!(ids, want);
}

#[test]
fn a_run_that_fails_returns_what_it_captured_with_the_error() {
    let (base, _) = portal(1000);
    let result = run(&json!({"url": format!("{base}/"), "steps": [
        {"action": "content"},
        {"action": "click", "selector": "#nothing-here"},
        {"action": "content"}
    ]}))
    .expect("partial result, not an Err");
    assert_eq!(result["status"], "error");
    assert!(result["error"]
        .as_str()
        .unwrap_or("")
        .contains("selector not found"));
    assert_eq!(result["captures"].as_array().map(Vec::len), Some(1));
    assert!(texts(&result).contains("ITEM-001"));
}

#[test]
fn a_run_that_fails_before_any_capture_is_still_an_error() {
    let (base, _) = portal(1000);
    let err = run(&json!({"url": format!("{base}/"), "steps": [{"action": "click", "selector": "#nothing-here"}]}))
        .unwrap_err();
    assert!(err.contains("selector not found"));
}

#[test]
fn a_dropdown_value_a_field_and_the_chosen_button_reach_the_form_submission() {
    let (base, _) = echo_form();
    let result = run(&json!({"url": format!("{base}/"), "steps": [
        {"action": "fill", "selector": "input[name=q]", "value": "hello world"},
        {"action": "select", "selector": "select[name=s]", "label": "Two"},
        {"action": "check", "selector": "input[name=c]"},
        {"action": "submit", "selector": "form", "button": "#b2"},
        {"action": "content"}
    ]}))
    .expect("form workflow");
    let text = texts(&result);
    assert!(
        text.contains("q=hello+world") || text.contains("q=hello%20world"),
        "{text}"
    );
    assert!(text.contains("s=o2"), "{text}");
    assert!(text.contains("c=on"), "{text}");
    assert!(text.contains("b2=Two"), "the chosen button is sent: {text}");
    assert!(!text.contains("b1="), "the other button is not: {text}");
}

#[test]
fn a_select_with_no_such_option_is_an_error_naming_it() {
    let (base, _) = echo_form();
    let err = run(&json!({"url": format!("{base}/"), "steps": [
        {"action": "select", "selector": "select[name=s]", "value": "nope"}
    ]}))
    .unwrap_err();
    assert!(err.contains("select option not found: nope"), "{err}");
}

#[test]
fn for_each_runs_its_steps_once_per_match_up_to_the_limit() {
    let (base, _) = echo_form();
    let result = run(&json!({"url": format!("{base}/"), "steps": [
        {"action": "for_each", "selector": "a.r", "limit": 2, "steps": [
            {"action": "click", "selector": "a.r", "nth": "{i}"},
            {"action": "content"}
        ]}
    ]}))
    .expect("for_each workflow");
    let caps = result["captures"].as_array().expect("captures");
    assert_eq!(caps.len(), 2, "{result}");
    assert!(
        caps[0]["markdown"]
            .as_str()
            .unwrap_or("")
            .contains("__EVENTARGUMENT=0"),
        "{result}"
    );
    assert!(
        caps[1]["markdown"]
            .as_str()
            .unwrap_or("")
            .contains("__EVENTARGUMENT=1"),
        "{result}"
    );
}

/// A page with a form of every control kind and three postback links; a POST answers with the raw body it received.
fn echo_form() -> (String, ()) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind echo");
    let base = format!("http://{}", listener.local_addr().expect("echo address"));
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut request = Vec::new();
            let mut chunk = [0_u8; 2048];
            let mut head_end = None;
            while head_end.is_none() {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => request.extend_from_slice(&chunk[..n]),
                }
                head_end = request.windows(4).position(|w| w == b"\r\n\r\n");
            }
            let Some(he) = head_end else { continue };
            let head = String::from_utf8_lossy(&request[..he]).to_string();
            let want: usize = head
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().parse().unwrap_or(0))
                })
                .unwrap_or(0);
            while request.len() < he + 4 + want {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => request.extend_from_slice(&chunk[..n]),
                }
            }
            let body = String::from_utf8_lossy(&request[he + 4..]).to_string();
            let echoed = if head.starts_with("POST") {
                format!("<p>POSTED {}</p>", body.replace("%24", "$"))
            } else {
                String::new()
            };
            let page = format!(
                "<html><body>{echoed}<h1>Form</h1><form id=\"aspnetForm\" method=\"post\" action=\"./Echo.aspx\">\
                 <input type=\"hidden\" name=\"__EVENTTARGET\" value=\"\"><input type=\"hidden\" name=\"__EVENTARGUMENT\" value=\"\">\
                 <input type=\"text\" name=\"q\" value=\"\"><select name=\"s\"><option value=\"o1\">One</option><option value=\"o2\">Two</option></select>\
                 <input type=\"checkbox\" name=\"c\" value=\"on\"><input type=\"submit\" name=\"b1\" value=\"One\" id=\"b1\">\
                 <input type=\"submit\" name=\"b2\" value=\"Two\" id=\"b2\">\
                 <a class=\"r\" href=\"javascript:__doPostBack('r','0')\">r0</a><a class=\"r\" href=\"javascript:__doPostBack('r','1')\">r1</a>\
                 <a class=\"r\" href=\"javascript:__doPostBack('r','2')\">r2</a></form></body></html>"
            );
            let response = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
            let _ = stream.write_all(response.as_bytes());
        }
    });
    (base, ())
}

#[test]
fn a_page_sent_as_utf8_over_windows_1250_bytes_is_read_with_its_letters() {
    // the declaration is wrong; the bytes are windows-1250 ("Łukasz Żółkiewski", "Příliš žluťoučký kůň"): the repaired reading is the text
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("address"));
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut buf = [0_u8; 2048];
            let _ = stream.read(&mut buf);
            let text = "<html><body><main><h1>Spis</h1><p>\u{141}ukasz \u{17b}\u{f3}\u{142}kiewski a P\u{159}\u{ed}li\u{161} \u{17e}lu\u{165}ou\u{10d}k\u{fd} k\u{16f}\u{148} napsali \u{a7} 12 odst. 3 zákona o soudech a soudcích.</p></main></body></html>";
            let (bytes, _, _) = encoding_rs::WINDOWS_1250.encode(text);
            let head = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len());
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&bytes);
        }
    });
    let result = run(&json!({"url": format!("{base}/"), "steps": [{"action": "content"}]}))
        .expect("decoded");
    let text = texts(&result);
    assert!(
        text.contains("\u{141}ukasz \u{17b}\u{f3}\u{142}kiewski"),
        "{text}"
    );
    assert!(
        text.contains("P\u{159}\u{ed}li\u{161} \u{17e}lu\u{165}ou\u{10d}k\u{fd} k\u{16f}\u{148}"),
        "{text}"
    );
    assert!(!text.contains('\u{fffd}'), "{text}");
}

#[test]
fn nesting_past_the_cap_builds_no_elements() {
    // 300,000 nested <div> used to be 300,000 elements (2,000,000 of them were 1.3 GB)
    let html = format!(
        "<html><body>{}text{}</body></html>",
        "<div>".repeat(300_000),
        "</div>".repeat(300_000)
    );
    let doc = crate::headless::build_document(&html, "http://x.test/");
    assert!(
        doc.elements.len() < 1_000,
        "{} elements",
        doc.elements.len()
    );
    assert!(doc.serialize_html().contains("text"));
}
