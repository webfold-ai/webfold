//! The HTTP side of a CDP endpoint, as Chrome serves it: `/json/version`, `/json` and `/json/list`,
//! `/json/new`, `/json/close/<id>`, `/json/activate/<id>`, `/json/protocol`, and websocket paths
//! `/devtools/browser/<id>` and `/devtools/page/<id>`.
//!
//! Puppeteer's `browserURL`, Playwright's `connectOverCDP("http://…")`, chrome-remote-interface, Selenium's
//! `debuggerAddress`, agent-browser and Chrome DevTools MCP all find the websocket through these endpoints rather than
//! being handed one, so an endpoint that only accepts a websocket handshake is unreachable to them.

use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// How a connection opened.
pub(super) enum Route {
    /// A websocket upgrade; `page` is set for `/devtools/page/<id>` (a connection that speaks to one page).
    WebSocket { page: Option<u64> },
    /// An HTTP request that was answered and needs no more work.
    Answered,
    /// Not a request we understand.
    Drop,
}

/// Read the request head without consuming it, so a websocket handshake can still be accepted from the same
/// bytes.
async fn peek_head(stream: &TcpStream) -> Option<String> {
    let mut buf = vec![0u8; 8192];
    for _ in 0..200 {
        let n = stream.peek(&mut buf).await.ok()?;
        if n == 0 {
            return None;
        }
        if let Some(end) = buf[..n].windows(4).position(|w| w == b"\r\n\r\n") {
            return Some(String::from_utf8_lossy(&buf[..end]).into_owned());
        }
        if n == buf.len() {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    None
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().skip(1).find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

fn descriptor(id: u64, host: &str, url: &str, title: &str) -> Value {
    json!({
        "description": "",
        "devtoolsFrontendUrl": format!("/devtools/inspector.html?ws={host}/devtools/page/{id}"),
        "id": id.to_string(),
        "title": title,
        "type": "page",
        "url": url,
        "webSocketDebuggerUrl": format!("ws://{host}/devtools/page/{id}"),
    })
}

async fn respond(stream: &mut TcpStream, status: &str, ctype: &str, body: &str) {
    let msg = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(msg.as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// The page descriptors Chrome's `/json/list` would give.
async fn list(engine: &Arc<Mutex<Engine>>, host: &str) -> Vec<Value> {
    let eng = engine.lock().await;
    eng.page_ids()
        .into_iter()
        .map(|id| {
            let url = eng.page_url(id).unwrap_or("about:blank").to_string();
            let title = eng
                .with_document(id, |d| d.title.clone())
                .unwrap_or_default();
            descriptor(id, host, &url, &title)
        })
        .collect()
}

/// Classify a new connection. Answers plain HTTP itself; leaves a websocket handshake unread for the caller.
pub(super) async fn route(
    stream: &mut TcpStream,
    engine: &Arc<Mutex<Engine>>,
    browser_id: &str,
) -> Route {
    let Some(head) = peek_head(stream).await else {
        return Route::Drop;
    };
    let first = head.lines().next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or("/"));
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    // Playwright asks for `/json/version/`; Chrome answers with or without the slash.
    let path = if path.len() > 1 {
        path.trim_end_matches('/')
    } else {
        path
    };
    let host = header(&head, "host")
        .unwrap_or("127.0.0.1:9222")
        .to_string();

    if header(&head, "upgrade").is_some_and(|u| u.eq_ignore_ascii_case("websocket")) {
        let page = path
            .strip_prefix("/devtools/page/")
            .and_then(|id| id.parse::<u64>().ok());
        if path.starts_with("/devtools/page/") && page.is_none() {
            respond(stream, "404 Not Found", "text/plain", "No such target").await;
            return Route::Drop;
        }
        if let Some(id) = page {
            if !engine.lock().await.page_ids().contains(&id) {
                respond(stream, "404 Not Found", "text/plain", "No such target").await;
                return Route::Drop;
            }
        }
        return Route::WebSocket { page };
    }

    // The request body (PUT /json/new has none) is not needed; consume the head so the reply is clean.
    let mut sink = vec![0u8; head.len() + 4];
    let _ = stream.read_exact(&mut sink).await;

    let json_ok = |v: Value| v.to_string();
    match (method, path) {
        (_, "/json/version") => {
            let v = super::dispatch::browser_version();
            let body = json!({
                "Browser": v["product"],
                "Protocol-Version": v["protocolVersion"],
                "User-Agent": v["userAgent"],
                "V8-Version": v["jsVersion"],
                "WebKit-Version": "537.36 (@7ab03afd1c9903523ed81ffbb459a307bcb8a0bf)",
                "webSocketDebuggerUrl": format!("ws://{host}/devtools/browser/{browser_id}"),
            });
            respond(
                stream,
                "200 OK",
                "application/json; charset=UTF-8",
                &json_ok(body),
            )
            .await;
        }
        (_, "/json" | "/json/list") => {
            let body = Value::Array(list(engine, &host).await);
            respond(
                stream,
                "200 OK",
                "application/json; charset=UTF-8",
                &json_ok(body),
            )
            .await;
        }
        ("PUT" | "GET", "/json/new") => {
            // Chrome's `/json/new?<url>` takes the URL as the whole query string.
            let url = if query.is_empty() {
                "about:blank"
            } else {
                query
            };
            let url = url.replace("%3A", ":").replace("%2F", "/");
            let id = engine.lock().await.new_page("about:blank");
            if url != "about:blank" {
                let _ = engine.lock().await.goto_async(id, &url).await;
            }
            let eng = engine.lock().await;
            let cur = eng.page_url(id).unwrap_or("about:blank").to_string();
            let title = eng
                .with_document(id, |d| d.title.clone())
                .unwrap_or_default();
            respond(
                stream,
                "200 OK",
                "application/json; charset=UTF-8",
                &json_ok(descriptor(id, &host, &cur, &title)),
            )
            .await;
        }
        (_, p) if p.starts_with("/json/close/") => {
            let id = p["/json/close/".len()..].parse::<u64>().ok();
            let known = match id {
                Some(id) if engine.lock().await.page_ids().contains(&id) => Some(id),
                _ => None,
            };
            match known {
                Some(id) => {
                    engine.lock().await.close_page(id);
                    respond(stream, "200 OK", "text/plain", "Target is closing").await;
                }
                None => respond(stream, "404 Not Found", "text/plain", "No such target id").await,
            }
        }
        (_, p) if p.starts_with("/json/activate/") => {
            let known = match p["/json/activate/".len()..].parse::<u64>().ok() {
                Some(id) => engine.lock().await.page_ids().contains(&id),
                None => false,
            };
            if known {
                respond(stream, "200 OK", "text/plain", "Target activated").await;
            } else {
                respond(stream, "404 Not Found", "text/plain", "No such target id").await;
            }
        }
        (_, "/json/protocol") => {
            respond(
                stream,
                "200 OK",
                "application/json; charset=UTF-8",
                &json_ok(super::caps::capability_report()),
            )
            .await;
        }
        _ => respond(stream, "404 Not Found", "text/plain", "Not found").await,
    }
    Route::Answered
}
