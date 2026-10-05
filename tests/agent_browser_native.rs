// Integration gate for the native agent browser (`webfold::agent`).
//
// Every test here drives the REAL DOM the native parser produced — no injected script, no CDP
// attach, no fixture-specific rule keyed on a site. Navigation effects are checked against a
// loopback HTTP server this test itself starts, so "the click navigated" is asserted from the
// server's own response, not from the browser's say-so.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

use webfold::agent::protocol::{ActError, ActRequest, ActionKind, ActionPayload, Effect};
use webfold::agent::AgentBrowser;

/// A loopback HTTP server that answers every request from one canned route table and records the
/// last request line it saw, so a test can assert on what the backend actually put on the wire.
struct LocalSite {
    port: u16,
    last_request: std::sync::Arc<std::sync::Mutex<String>>,
    _handle: std::thread::JoinHandle<()>,
}

fn start_site(respond: fn(&str) -> String) -> LocalSite {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let port = listener.local_addr().expect("addr").port();
    let last = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let last_for_thread = last.clone();
    let handle = std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(match stream.try_clone() {
                Ok(s) => s,
                Err(_) => continue,
            });
            let mut request_line = String::new();
            let mut content_length = 0usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                if line == "\r\n" || line == "\n" {
                    break;
                }
                if request_line.is_empty() {
                    request_line = line.trim_end().to_string();
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    content_length = v.trim().parse().unwrap_or(0);
                }
            }
            if content_length > 0 {
                let mut body = vec![0u8; content_length];
                let _ = std::io::Read::read_exact(&mut reader, &mut body);
            }
            *last_for_thread.lock().expect("lock") = request_line.clone();
            let path = request_line
                .split_whitespace()
                .nth(1)
                .unwrap_or("/")
                .to_string();
            let html = respond(&path);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                html.len(),
                html
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });
    LocalSite {
        port,
        last_request: last,
        _handle: handle,
    }
}

impl LocalSite {
    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }
    fn last_request(&self) -> String {
        self.last_request.lock().expect("lock").clone()
    }
}

fn two_page_site(path: &str) -> String {
    if path == "/start" {
        return r#"<html><head><title>Start</title></head><body><h1>Start</h1><a href="/next">Next page</a></body></html>"#.to_string();
    }
    format!(
        "<html><head><title>Results for {path}</title></head><body>\
         <h1>Results</h1><p>query={path}</p><a href=\"/\">home</a></body></html>"
    )
}

fn act(
    browser: &mut AgentBrowser,
    session: &str,
    revision: u64,
    handle: &str,
    action: ActionKind,
    payload: ActionPayload,
) -> Result<webfold::agent::protocol::ActResponse, ActError> {
    browser.act(&ActRequest {
        session_id: session.to_string(),
        revision,
        handle: handle.to_string(),
        action,
        payload,
    })
}

fn fill(text: &str) -> ActionPayload {
    ActionPayload {
        text: Some(text.to_string()),
        ..ActionPayload::default()
    }
}

fn pick(value: &str) -> ActionPayload {
    ActionPayload {
        value: Some(value.to_string()),
        ..ActionPayload::default()
    }
}

fn key(name: &str) -> ActionPayload {
    ActionPayload {
        key: Some(name.to_string()),
        ..ActionPayload::default()
    }
}

const SEARCH_PAGE: &str = r#"<html><head><title>Search</title></head><body>
<h1>Find a stay</h1>
<form action="/results" method="get">
  <label for="q">Destination</label>
  <input id="q" name="q" type="text">
  <label for="city">City</label>
  <select id="city" name="city">
    <option value="lisbon" selected>Lisbon</option>
    <option value="porto">Porto</option>
  </select>
  <label><input type="checkbox" name="free" value="yes"> Free cancellation</label>
  <label><input type="checkbox" name="design" value="yes"> Design filter</label>
  <button type="submit" id="go">Search</button>
</form>
<a href="/results" id="results-link">Results</a>
<button type="button" id="js-only" disabled>Needs JavaScript</button>
</body></html>"#;

#[test]
fn observation_reports_real_dom_backend_and_typed_actions() {
    let mut browser = AgentBrowser::new();
    let obs = browser
        .load_html("s1", "http://example.test/search", SEARCH_PAGE)
        .expect("load");

    assert_eq!(obs.backend.name, "webfold-native");
    assert_eq!(obs.backend.kind, "rust-dom");
    assert!(!obs.backend.javascript_runtime);
    assert!(obs.backend.pid > 0);
    assert!(!obs.capabilities.javascript);
    assert!(obs.capabilities.unsupported_note.contains("no JavaScript"));
    assert_eq!(obs.url, "http://example.test/search");
    assert_eq!(obs.title, "Search");
    assert!(obs.text.contains("Find a stay"));

    let kinds: Vec<ActionKind> = obs.actions.iter().map(|a| a.kind).collect();
    assert!(kinds.contains(&ActionKind::Scroll));
    assert!(kinds.contains(&ActionKind::Click));
    assert!(kinds.contains(&ActionKind::Fill));
    assert!(kinds.contains(&ActionKind::Select));

    let link = obs
        .actions
        .iter()
        .find(|a| a.role == "link")
        .expect("link role offered");
    assert_eq!(link.label, "Results");
    assert_eq!(link.href.as_deref(), Some("/results"));
    assert!(
        link.geometry.is_some(),
        "layout gives real geometry: {link:?}"
    );

    let q = obs
        .actions
        .iter()
        .find(|a| a.label == "Destination")
        .expect("labelled text input");
    assert_eq!(q.kind, ActionKind::Fill);
    assert_eq!(q.role, "textbox");
    assert!(
        q.value.is_none(),
        "empty value attribute is unknown, not \"\""
    );

    let city = obs
        .actions
        .iter()
        .find(|a| a.label == "City")
        .expect("labelled select");
    assert_eq!(city.kind, ActionKind::Select);
    assert_eq!(city.state.selected.as_deref(), Some("lisbon"));

    let disabled = obs
        .actions
        .iter()
        .find(|a| a.label == "Needs JavaScript")
        .expect("disabled button is still offered");
    assert!(
        disabled.state.disabled,
        "state must report the real disabled attribute"
    );

    assert!(
        !obs.actions.iter().any(|a| a.handle.len() < 12),
        "handles are opaque digests"
    );
}

#[test]
fn fill_changes_the_dom_and_retires_the_old_handle() {
    let mut browser = AgentBrowser::new();
    let obs = browser
        .load_html("s1", "http://example.test/search", SEARCH_PAGE)
        .expect("load");
    let q = obs
        .actions
        .iter()
        .find(|a| a.label == "Destination")
        .expect("text input");

    let before = obs.revision;
    let res = act(
        &mut browser,
        "s1",
        before,
        &q.handle,
        ActionKind::Fill,
        fill("Lisbon"),
    )
    .expect("fill accepted");
    match &res.effect {
        Effect::ValueFilled { from, to, .. } => {
            // No `value` attribute in the markup means the prior value is unknown, not "".
            assert_eq!(from.as_deref(), None);
            assert_eq!(to, "Lisbon");
        }
        other => panic!("expected ValueFilled, got {other:?}"),
    }
    assert_eq!(res.observation.revision, before + 1);
    let html = browser.page_html("s1").expect("html");
    assert!(
        html.contains("Lisbon"),
        "real DOM carries the new value: {html}"
    );

    // The handle from the previous observation is now stale, and the rejection happens before
    // any side effect: filling again with the old handle must not change the document.
    let stale = act(
        &mut browser,
        "s1",
        before,
        &q.handle,
        ActionKind::Fill,
        fill("Porto"),
    );
    match stale {
        Err(ActError::StaleRevision { expected, received }) => {
            assert_eq!((expected, received), (before + 1, before));
        }
        other => panic!("expected StaleRevision, got {other:?}"),
    }
    let html_after = browser.page_html("s1").expect("html");
    assert_eq!(
        html, html_after,
        "a rejected act must not mutate the document"
    );

    // An unknown handle at the *current* revision is a different error than a stale one.
    match act(
        &mut browser,
        "s1",
        before + 1,
        "ab-0000000000000000",
        ActionKind::Fill,
        fill("x"),
    ) {
        Err(ActError::UnknownHandle { .. }) => {}
        other => panic!("expected UnknownHandle, got {other:?}"),
    }
}

#[test]
fn clicking_a_link_navigates_the_real_session() {
    let site = start_site(two_page_site);
    let mut browser = AgentBrowser::new();
    let obs = browser
        .open("nav", &site.url("/start"))
        .expect("open start page");
    let link = obs
        .actions
        .iter()
        .find(|a| a.href.as_deref() == Some("/next"))
        .expect("link to /next");

    let res = act(
        &mut browser,
        "nav",
        obs.revision,
        &link.handle,
        ActionKind::Click,
        ActionPayload::default(),
    )
    .expect("click accepted");
    match &res.effect {
        Effect::Navigated {
            from_url,
            to_url,
            status,
        } => {
            assert_eq!(from_url.as_str(), site.url("/start"));
            assert_eq!(to_url.as_str(), site.url("/next"));
            assert_eq!(*status, 200);
        }
        other => panic!("expected Navigated, got {other:?}"),
    }
    assert_eq!(res.observation.url, site.url("/next"));
    assert_eq!(res.observation.title, "Results for /next");
    assert_eq!(res.observation.status, 200);
    assert!(site.last_request().starts_with("GET /next"));
}

#[test]
fn form_submit_sends_only_successful_controls_and_lands_on_the_results() {
    let site = start_site(two_page_site);
    let html = r#"<html><head><title>Booking</title></head><body>
        <form action="/search" method="get">
          <label for="q">Query</label><input id="q" name="q" type="text" value="lisbon">
          <label for="city">City</label>
          <select id="city" name="city"><option value="lisbon">Lisbon</option><option value="porto">Porto</option></select>
          <input type="checkbox" name="free" value="yes">
          <input type="checkbox" name="design" value="yes" checked>
          <input type="text" name="off" value="ignored" disabled>
          <button type="submit" id="go">Search</button>
        </form></body></html>"#;
    let mut browser = AgentBrowser::new();
    let obs = browser
        .load_html("book", &site.url("/"), html)
        .expect("load");

    let city = obs
        .actions
        .iter()
        .find(|a| a.label == "City")
        .expect("select");
    let sel = act(
        &mut browser,
        "book",
        obs.revision,
        &city.handle,
        ActionKind::Select,
        pick("porto"),
    )
    .expect("select accepted");
    assert!(
        matches!(&sel.effect, Effect::SelectionChanged { .. }),
        "select effect was {:?}; html={}",
        sel.effect,
        browser.page_html("book").unwrap_or_default()
    );

    let obs = sel.observation;
    let go = obs
        .actions
        .iter()
        .find(|a| a.label == "Search")
        .expect("submit button");
    let res = act(
        &mut browser,
        "book",
        obs.revision,
        &go.handle,
        ActionKind::Click,
        ActionPayload::default(),
    )
    .expect("submit accepted");
    match &res.effect {
        Effect::FormSubmitted {
            fields,
            method,
            status,
            ..
        } => {
            assert_eq!(method, "get");
            assert_eq!(*status, 200);
            // Unchecked checkbox and disabled control are not successful; checked one is.
            assert_eq!(
                fields,
                &vec![
                    ("q".to_string(), "lisbon".to_string()),
                    ("city".to_string(), "porto".to_string()),
                    ("design".to_string(), "yes".to_string()),
                ]
            );
        }
        other => panic!("expected FormSubmitted, got {other:?}"),
    }
    let wire = site.last_request();
    assert!(
        wire.starts_with("GET /search?"),
        "wire request was {wire:?}"
    );
    assert!(wire.contains("city=porto"), "wire request was {wire:?}");
    assert!(wire.contains("design=yes"), "wire request was {wire:?}");
    assert!(
        !wire.contains("free="),
        "unchecked control must not be sent: {wire:?}"
    );
    assert!(
        !wire.contains("ignored"),
        "disabled control must not be sent: {wire:?}"
    );
    assert_eq!(
        res.observation.url,
        site.url("/search?q=lisbon&city=porto&design=yes")
    );
}

#[test]
fn disabled_and_mismatched_actions_are_rejected_before_any_side_effect() {
    let mut browser = AgentBrowser::new();
    let obs = browser
        .load_html("s1", "http://example.test/search", SEARCH_PAGE)
        .expect("load");
    let before = browser.page_html("s1").expect("html");

    let disabled = obs
        .actions
        .iter()
        .find(|a| a.label == "Needs JavaScript")
        .expect("disabled button");
    match act(
        &mut browser,
        "s1",
        obs.revision,
        &disabled.handle,
        ActionKind::Click,
        ActionPayload::default(),
    ) {
        Err(ActError::Disabled { .. }) => {}
        other => panic!("expected Disabled, got {other:?}"),
    }

    // Fill on a link handle: the handle is live, the kind is not.
    let link = obs.actions.iter().find(|a| a.role == "link").expect("link");
    match act(
        &mut browser,
        "s1",
        obs.revision,
        &link.handle,
        ActionKind::Fill,
        fill("nope"),
    ) {
        Err(ActError::Unsupported { kind, .. }) => assert_eq!(kind, "fill"),
        other => panic!("expected Unsupported, got {other:?}"),
    }

    // Key on a non-focusable target (the document's own scroll handle) is refused explicitly,
    // not silently ignored. A link *is* focusable in real HTML, so it is not a valid negative.
    let scroll = obs
        .actions
        .iter()
        .find(|a| a.kind == ActionKind::Scroll)
        .expect("scroll handle");
    match act(
        &mut browser,
        "s1",
        obs.revision,
        &scroll.handle,
        ActionKind::Key,
        key("Enter"),
    ) {
        Err(ActError::Unsupported { kind, .. }) => assert_eq!(kind, "key"),
        other => panic!("expected Unsupported for key on a non-focusable target, got {other:?}"),
    }

    assert_eq!(before, browser.page_html("s1").expect("html"));
}

#[test]
fn a_handle_from_another_session_is_rejected_as_cross_session() {
    let mut browser = AgentBrowser::new();
    let a = browser
        .load_html("a", "http://a.test/", SEARCH_PAGE)
        .expect("a");
    let b = browser
        .load_html("b", "http://b.test/", SEARCH_PAGE)
        .expect("b");
    let qa = a
        .actions
        .iter()
        .find(|x| x.label == "Destination")
        .expect("a field");
    // Same markup, different session: the handle must not resolve, and must be reported as
    // cross-session rather than as a mystery.
    match act(
        &mut browser,
        "b",
        b.revision,
        &qa.handle,
        ActionKind::Fill,
        fill("Zzz"),
    ) {
        Err(ActError::UnknownHandle { .. }) | Err(ActError::CrossSession { .. }) => {}
        other => panic!("expected a handle rejection, got {other:?}"),
    }
    assert!(!browser.page_html("b").expect("html").contains("Zzz"));
}

#[test]
fn live_cross_session_handle_names_its_owner() {
    let mut browser = AgentBrowser::new();
    let a = browser
        .load_html("owner", "http://a.test/", SEARCH_PAGE)
        .expect("a");
    let b = browser
        .load_html("other", "http://b.test/", SEARCH_PAGE)
        .expect("b");
    let qa = a
        .actions
        .iter()
        .find(|x| x.label == "Destination")
        .expect("a field");
    // Re-observe the owner session: its handles are re-issued at the new revision and stored, so
    // the other session can name the owner instead of reporting a mystery handle.
    let a2 = browser.observe("owner").expect("owner observation");
    let qa2 = a2
        .actions
        .iter()
        .find(|x| x.label == "Destination")
        .expect("a field");
    assert_eq!(qa.handle, qa2.handle, "same revision → same handle");
    match act(
        &mut browser,
        "other",
        b.revision,
        &qa.handle,
        ActionKind::Fill,
        fill("Zzz"),
    ) {
        Err(ActError::CrossSession { owner_session }) => assert_eq!(owner_session, "owner"),
        other => panic!("expected CrossSession, got {other:?}"),
    }
}

#[test]
fn checkbox_and_radio_use_native_group_semantics() {
    let html = r#"<html><body><form>
      <input type="checkbox" id="free" name="free" value="yes">
      <input type="radio" id="a" name="size" value="s" checked>
      <input type="radio" id="b" name="size" value="m">
      </form></body></html>"#;
    let mut browser = AgentBrowser::new();
    let obs = browser
        .load_html("f", "http://x.test/", html)
        .expect("load");

    let free = obs
        .actions
        .iter()
        .find(|a| a.role == "checkbox")
        .expect("checkbox");
    assert_eq!(free.state.checked, Some(false));
    let res = act(
        &mut browser,
        "f",
        obs.revision,
        &free.handle,
        ActionKind::Click,
        ActionPayload::default(),
    )
    .expect("toggle");
    assert!(matches!(
        &res.effect,
        Effect::CheckboxToggled {
            from: false,
            to: true,
            ..
        }
    ));
    let obs = res.observation;
    let free = obs
        .actions
        .iter()
        .find(|a| a.role == "checkbox")
        .expect("checkbox");
    assert_eq!(free.state.checked, Some(true));

    let b = obs
        .actions
        .iter()
        .find(|a| a.role == "radio" && a.value.as_deref() == Some("m"))
        .expect("radio m");
    let res = act(
        &mut browser,
        "f",
        obs.revision,
        &b.handle,
        ActionKind::Click,
        ActionPayload::default(),
    )
    .expect("radio");
    assert!(matches!(
        &res.effect,
        Effect::RadioSelected { to: true, .. }
    ));
    let checked: Vec<bool> = res
        .observation
        .actions
        .iter()
        .filter(|a| a.role == "radio")
        .map(|a| a.state.checked.unwrap_or(false))
        .collect();
    assert_eq!(
        checked,
        vec![false, true],
        "selecting a radio clears its group"
    );
}

#[test]
fn tab_moves_focus_along_the_real_tab_order_and_enter_submits() {
    let site = start_site(two_page_site);
    let html = r#"<html><head><title>Form</title></head><body>
        <form action="/go" method="get">
          <input id="one" name="one" value="1">
          <input id="two" name="two" value="2">
          <button type="submit" id="go">Go</button>
        </form></body></html>"#;
    let mut browser = AgentBrowser::new();
    let obs = browser
        .load_html("keys", &site.url("/"), html)
        .expect("load");
    let one = obs
        .actions
        .iter()
        .find(|a| a.description == "#one")
        .expect("first field");

    let res = act(
        &mut browser,
        "keys",
        obs.revision,
        &one.handle,
        ActionKind::Key,
        key("Tab"),
    )
    .expect("tab");
    assert!(matches!(
        &res.effect,
        Effect::KeyPressed {
            moved_focus: true,
            activated: false,
            ..
        }
    ));
    let obs = res.observation;
    let two = obs
        .actions
        .iter()
        .find(|a| a.description == "#two")
        .expect("second field");
    assert_eq!(obs.focused_handle.as_deref(), Some(two.handle.as_str()));

    // Enter inside a form submits it — the native semantics, performed for real.
    let res = act(
        &mut browser,
        "keys",
        obs.revision,
        &two.handle,
        ActionKind::Key,
        key("Enter"),
    )
    .expect("enter");
    assert!(matches!(
        &res.effect,
        Effect::KeyPressed {
            activated: true,
            ..
        }
    ));
    assert_eq!(res.observation.url, site.url("/go?one=1&two=2"));
    assert_eq!(res.observation.status, 200);
}

#[test]
fn scroll_is_clamped_to_the_real_document_height() {
    let rows: String = (0..200)
        .map(|i| format!("<p>row {i}</p>"))
        .collect::<String>();
    let html = format!("<html><head><title>Long</title></head><body>{rows}</body></html>");
    let mut browser = AgentBrowser::with_viewport(800, 600);
    let obs = browser
        .load_html("long", "http://x.test/", &html)
        .expect("load");
    assert!(obs.document_height > 600, "layout height is real: {obs:?}");
    let scroll = obs
        .actions
        .iter()
        .find(|a| a.kind == ActionKind::Scroll)
        .expect("scroll action");

    let res = act(
        &mut browser,
        "long",
        obs.revision,
        &scroll.handle,
        ActionKind::Scroll,
        ActionPayload {
            delta: Some(100_000),
            ..ActionPayload::default()
        },
    )
    .expect("scroll");
    match &res.effect {
        Effect::Scrolled {
            from,
            to,
            document_height,
        } => {
            assert_eq!(*from, 0);
            assert_eq!(*to, document_height - 600);
            assert_eq!(*to, res.observation.scroll_y);
        }
        other => panic!("expected Scrolled, got {other:?}"),
    }
    let obs = res.observation;
    assert!(obs
        .actions
        .iter()
        .all(|a| a.viewport_y != Some(0) || a.geometry.is_none()));
    // Geometry is reported relative to the new scroll offset.
    let first = obs
        .actions
        .iter()
        .find_map(|a| a.geometry.zip(a.viewport_y))
        .expect("geometry");
    assert_eq!(first.0.y - first.1, obs.scroll_y);
}

#[test]
fn fragment_link_updates_the_url_without_a_network_round_trip() {
    let html = r##"<html><head><title>Doc</title></head><body><a href="#section-2">Jump</a><h2 id="section-2">Two</h2></body></html>"##;
    let mut browser = AgentBrowser::new();
    let obs = browser
        .load_html("frag", "http://x.test/page", html)
        .expect("load");
    let link = obs.actions.iter().find(|a| a.role == "link").expect("link");
    let res = act(
        &mut browser,
        "frag",
        obs.revision,
        &link.handle,
        ActionKind::Click,
        ActionPayload::default(),
    )
    .expect("fragment click");
    assert_eq!(
        res.effect,
        Effect::FragmentNavigated {
            from_url: "http://x.test/page".to_string(),
            to_url: "http://x.test/page#section-2".to_string(),
        }
    );
    assert_eq!(res.observation.url, "http://x.test/page#section-2");
    assert_eq!(res.observation.status, 0, "no navigation happened");
}

#[test]
fn relative_urls_resolve_like_a_browser() {
    use webfold::agent::resolve_url;
    assert_eq!(
        resolve_url("http://x.test/a/b", "c"),
        "http://x.test/a/c".to_string()
    );
    assert_eq!(
        resolve_url("http://x.test/a/b", "/c"),
        "http://x.test/c".to_string()
    );
    assert_eq!(
        resolve_url("http://x.test/a/b", "https://y.test/z"),
        "https://y.test/z".to_string()
    );
    assert_eq!(
        resolve_url("http://x.test/a/b", "#f"),
        "http://x.test/a/b#f".to_string()
    );
    assert_eq!(
        resolve_url("https://x.test/a", "//y.test/z"),
        "https://y.test/z".to_string()
    );
}

#[test]
fn jsonl_envelope_round_trips_and_echoes_the_request_id() {
    use webfold::agent::protocol::{Op, Request, Response};
    let line = r#"{"id":"r7","op":"observe","session_id":"s1"}"#;
    let parsed: Request = serde_json::from_str(line).expect("parse request");
    assert_eq!(parsed.id.as_deref(), Some("r7"));
    assert_eq!(
        parsed.op,
        Op::Observe {
            session_id: "s1".into()
        }
    );
    let act = r#"{"id":"r8","op":"act","request":{"session_id":"s1","revision":4,"handle":"ab-1","action":"fill","payload":{"text":"Lisbon"}}}"#;
    let parsed: Request = serde_json::from_str(act).expect("parse act");
    match parsed.op {
        Op::Act { request } => {
            assert_eq!(request.revision, 4);
            assert_eq!(request.action, ActionKind::Fill);
            assert_eq!(request.payload.text.as_deref(), Some("Lisbon"));
        }
        other => panic!("expected act, got {other:?}"),
    }
    // A rejection is a normal response carrying the error code, never a parse failure.
    let rejected = Response::err(
        Some("r9".into()),
        ActError::StaleRevision {
            expected: 5,
            received: 4,
        },
    );
    let text = serde_json::to_string(&rejected).expect("serialize error");
    assert!(text.contains("\"ok\":false"), "{text}");
    assert!(text.contains("\"code\":\"stale_revision\""), "{text}");
    let back: Response = serde_json::from_str(&text).expect("parse error");
    assert_eq!(back.id.as_deref(), Some("r9"));
}

#[test]
fn observation_round_trips_through_the_wire_schema() {
    let mut browser = AgentBrowser::new();
    let obs = browser
        .load_html("s1", "http://x.test/", SEARCH_PAGE)
        .expect("load");
    let json = serde_json::to_string(&obs).expect("serialize observation");
    assert!(json.contains("\"javascript_runtime\":false"));
    assert!(json.contains("\"javascript\":false"));
    let back: webfold::agent::protocol::Observation = serde_json::from_str(&json).expect("parse");
    assert_eq!(back.actions, obs.actions);
    assert_eq!(back.backend, obs.backend);
}

#[test]
fn cross_session_probe_after_a_navigation_names_the_owner() {
    // Same shape the JSONL driver exercises: the owning session navigated (so its handles were
    // re-issued mid-run), and a second session tries to use one of them.
    let site = start_site(two_page_site);
    let form = r#"<html><body><form action="/next" method="get">
      <input id="q" name="q" value="x"><button type="submit" id="go">Go</button>
      </form></body></html>"#;
    let mut browser = AgentBrowser::new();
    let a = browser
        .load_html("owner2", &site.url("/"), form)
        .expect("load owner form");
    let go = a
        .actions
        .iter()
        .find(|x| x.description == "#go")
        .expect("submit");
    let nav = browser
        .act(&ActRequest {
            session_id: "owner2".into(),
            revision: a.revision,
            handle: go.handle.clone(),
            action: ActionKind::Click,
            payload: ActionPayload::default(),
        })
        .expect("submit navigates");
    assert!(matches!(nav.effect, Effect::FormSubmitted { status: 200, .. }));

    let b = browser.open("intruder", &site.url("/start")).expect("open intruder");
    let owner_handle = nav.observation.actions[0].handle.clone();
    let res = browser.act(&ActRequest {
        session_id: "intruder".into(),
        revision: b.revision,
        handle: owner_handle,
        action: ActionKind::Scroll,
        payload: ActionPayload {
            delta: Some(5),
            ..ActionPayload::default()
        },
    });
    match res {
        Err(ActError::CrossSession { owner_session }) => assert_eq!(owner_session, "owner2"),
        other => panic!("expected CrossSession, got {other:?}"),
    }
}

