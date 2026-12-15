//! Connections a page holds open: `WebSocket` and `EventSource`.
//!
//! The page's interpreter is synchronous, so each connection runs on a thread of its own (a small runtime for the async
//! client) and talks to the interpreter through channels: the interpreter polls [`Live::events`] between tasks and sends
//! [`Cmd`]s. Nothing here touches the DOM or calls into script.

pub(crate) mod eventsource;

use std::sync::mpsc::{channel, Receiver, Sender};

/// What the interpreter asks of a connection.
pub(crate) enum Cmd {
    Text(String),
    Binary(Vec<u8>),
    Close(Option<(u16, String)>),
}

/// What a connection reports.
#[derive(Debug, Clone)]
pub(crate) enum Event {
    /// The handshake finished (WebSocket) or the stream opened (EventSource).
    Open {
        protocol: String,
        status: u16,
        request_headers: Vec<(String, String)>,
        response_headers: Vec<(String, String)>,
    },
    /// A WebSocket message arrived.
    Text(String),
    Binary(Vec<u8>),
    /// A WebSocket message the page sent went out.
    Sent {
        text: bool,
        payload: String,
    },
    /// An EventSource message.
    Sse {
        event: String,
        id: String,
        data: String,
    },
    /// The connection failed (the page sees an `error` event).
    Error(String),
    /// The connection ended: `code` 1006 and `clean == false` when it did not close properly.
    Close {
        code: u16,
        reason: String,
        clean: bool,
    },
}

pub(crate) struct Live {
    pub events: Receiver<Event>,
    pub commands: tokio::sync::mpsc::UnboundedSender<Cmd>,
}

fn runtime() -> Option<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()
}

/// Open a WebSocket to `url` with the headers a browser would send.
pub(crate) fn spawn_websocket(
    url: String,
    protocols: Vec<String>,
    headers: Vec<(String, String)>,
) -> Live {
    let (tx, events) = channel::<Event>();
    let (commands, rx) = tokio::sync::mpsc::unbounded_channel::<Cmd>();
    std::thread::spawn(move || {
        let Some(rt) = runtime() else {
            let _ = tx.send(Event::Error("no runtime".into()));
            let _ = tx.send(Event::Close {
                code: 1006,
                reason: String::new(),
                clean: false,
            });
            return;
        };
        rt.block_on(websocket_task(url, protocols, headers, tx, rx));
    });
    Live { events, commands }
}

async fn websocket_task(
    url: String,
    protocols: Vec<String>,
    headers: Vec<(String, String)>,
    tx: Sender<Event>,
    mut rx: tokio::sync::mpsc::UnboundedReceiver<Cmd>,
) {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let fail = |tx: &Sender<Event>, message: String| {
        let _ = tx.send(Event::Error(message));
        let _ = tx.send(Event::Close {
            code: 1006,
            reason: String::new(),
            clean: false,
        });
    };
    let mut request = match url.as_str().into_client_request() {
        Ok(r) => r,
        Err(e) => return fail(&tx, format!("WebSocket connection to '{url}' failed: {e}")),
    };
    if !protocols.is_empty() {
        if let Ok(v) = protocols.join(", ").parse() {
            request.headers_mut().insert("Sec-WebSocket-Protocol", v);
        }
    }
    for (k, v) in &headers {
        if let (Ok(name), Ok(value)) = (
            k.parse::<tokio_tungstenite::tungstenite::http::HeaderName>(),
            v.parse(),
        ) {
            request.headers_mut().insert(name, value);
        }
    }
    let request_headers: Vec<(String, String)> = request
        .headers()
        .iter()
        .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    // `close()` while CONNECTING fails the connection (error, then an unclean 1006 close) instead of waiting for the handshake
    let connecting = async {
        match tokio_tungstenite::connect_async(request.clone()).await {
            Ok((ws, response)) => {
                let response_headers: Vec<(String, String)> = response
                    .headers()
                    .iter()
                    .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string()))
                    .collect();
                let protocol = response
                    .headers()
                    .get("sec-websocket-protocol")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                Ok((
                    Conn::Tls(ws),
                    protocol,
                    response.status().as_u16(),
                    response_headers,
                ))
            }
            // a server that answers `HTTP/1.0 101` (small test servers do; browsers accept it): the handshake again by hand
            Err(e) if e.to_string().contains("HTTP version") && url.starts_with("ws://") => {
                lenient_handshake(&request)
                    .await
                    .map(|(ws, p, st, h)| (Conn::Plain(ws), p, st, h))
            }
            Err(e) => Err(e.to_string()),
        }
    };
    let closed_early = async {
        loop {
            match rx.recv().await {
                Some(Cmd::Close(_)) | None => return,
                Some(_) => {}
            }
        }
    };
    tokio::select! {
        connected = connecting => match connected {
            Ok((ws, protocol, status, response_headers)) => {
                let _ = tx.send(Event::Open { protocol, status, request_headers, response_headers });
                match ws {
                    Conn::Tls(ws) => drive(ws, tx, rx).await,
                    Conn::Plain(ws) => drive(ws, tx, rx).await,
                }
            }
            Err(e) => fail(&tx, format!("WebSocket connection to '{url}' failed: {e}")),
        },
        () = closed_early => fail(&tx, format!("WebSocket connection to '{url}' failed: WebSocket is closed before the connection is established.")),
    }
}

enum Conn {
    Tls(
        tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
    ),
    Plain(tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>),
}

type Handshaken = (
    tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
    String,
    u16,
    Vec<(String, String)>,
);

/// The upgrade handshake over plain TCP, without insisting on the response's HTTP version.
async fn lenient_handshake(
    request: &tokio_tungstenite::tungstenite::http::Request<()>,
) -> Result<Handshaken, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
    let uri = request.uri();
    let host = uri.host().ok_or("no host")?;
    let port = uri.port_u16().unwrap_or(80);
    let mut stream = tokio::net::TcpStream::connect((host, port))
        .await
        .map_err(|e| e.to_string())?;
    let target = uri.path_and_query().map_or("/", |p| p.as_str());
    let mut head = format!("GET {target} HTTP/1.1\r\n");
    for (k, v) in request.headers() {
        head.push_str(&format!("{}: {}\r\n", k.as_str(), v.to_str().unwrap_or("")));
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    let end = loop {
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p + 4;
        }
        let n = stream.read(&mut chunk).await.map_err(|e| e.to_string())?;
        if n == 0 || buf.len() > 64 * 1024 {
            return Err("handshake response incomplete".into());
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    if buf.len() > end {
        return Err("data before the handshake finished".into());
    }
    let text = String::from_utf8_lossy(&buf[..end]).into_owned();
    let mut lines = text.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    if status != 101 {
        return Err(format!("Unexpected response code: {status}"));
    }
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let header = |n: &str| {
        headers
            .iter()
            .find(|(k, _)| k == n)
            .map(|(_, v)| v.as_str())
    };
    let key = request
        .headers()
        .get("sec-websocket-key")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if header("sec-websocket-accept") != Some(derive_accept_key(key.as_bytes()).as_str()) {
        return Err("Sec-WebSocket-Accept mismatch".into());
    }
    let protocol = header("sec-websocket-protocol").unwrap_or("").to_string();
    let ws = tokio_tungstenite::WebSocketStream::from_raw_socket(
        stream,
        tokio_tungstenite::tungstenite::protocol::Role::Client,
        None,
    )
    .await;
    Ok((ws, protocol, status, headers))
}

/// Run an open connection: frames in become events, the page's commands go out.
async fn drive<S>(
    mut ws: tokio_tungstenite::WebSocketStream<S>,
    tx: Sender<Event>,
    mut rx: tokio::sync::mpsc::UnboundedReceiver<Cmd>,
) where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
    use tokio_tungstenite::tungstenite::protocol::CloseFrame;
    use tokio_tungstenite::tungstenite::Message;
    let fail = |tx: &Sender<Event>, message: String| {
        let _ = tx.send(Event::Error(message));
        let _ = tx.send(Event::Close {
            code: 1006,
            reason: String::new(),
            clean: false,
        });
    };
    let mut closing = false;
    loop {
        tokio::select! {
            frame = ws.next() => match frame {
                Some(Ok(Message::Text(t))) => { let _ = tx.send(Event::Text(t.to_string())); }
                Some(Ok(Message::Binary(b))) => { let _ = tx.send(Event::Binary(b.to_vec())); }
                Some(Ok(Message::Close(c))) => {
                    let (code, reason) = c.map_or((1005, String::new()), |c| (u16::from(c.code), c.reason.to_string()));
                    let _ = tx.send(Event::Close { code, reason, clean: true });
                    return;
                }
                Some(Ok(_)) => {}
                Some(Err(e)) => return fail(&tx, format!("WebSocket error: {e}")),
                None => {
                    let _ = tx.send(Event::Close { code: if closing { 1005 } else { 1006 }, reason: String::new(), clean: closing });
                    return;
                }
            },
            cmd = rx.recv(), if !closing => match cmd {
                Some(Cmd::Text(t)) => {
                    let _ = tx.send(Event::Sent { text: true, payload: t.clone() });
                    if ws.send(Message::Text(t.into())).await.is_err() { return fail(&tx, "WebSocket send failed".into()); }
                }
                Some(Cmd::Binary(b)) => {
                    let _ = tx.send(Event::Sent { text: false, payload: String::from_utf8_lossy(&b).into_owned() });
                    if ws.send(Message::Binary(b.into())).await.is_err() { return fail(&tx, "WebSocket send failed".into()); }
                }
                Some(Cmd::Close(c)) => {
                    closing = true;
                    let frame = c.map(|(code, reason)| CloseFrame { code: CloseCode::from(code), reason: reason.into() });
                    let _ = ws.send(Message::Close(frame)).await;
                }
                None => closing = true,
            },
        }
    }
}

/// Open an EventSource stream; it reconnects after the server's `retry` delay when the stream ends.
pub(crate) fn spawn_eventsource(url: String, headers: Vec<(String, String)>) -> Live {
    let (tx, events) = channel::<Event>();
    let (commands, rx) = tokio::sync::mpsc::unbounded_channel::<Cmd>();
    std::thread::spawn(move || {
        crate::headless::net_runtime().block_on(eventsource_task(url, headers, tx, rx));
    });
    Live { events, commands }
}

async fn eventsource_task(
    url: String,
    headers: Vec<(String, String)>,
    tx: Sender<Event>,
    mut rx: tokio::sync::mpsc::UnboundedReceiver<Cmd>,
) {
    use transport::http_types::{HeaderMap, Method};
    use webfold_core::http_header::header_value;
    let mut parser = eventsource::EventSourceParser::new(String::new(), 3_000);
    loop {
        let mut hm = HeaderMap::new();
        hm.insert("Accept", header_value("text/event-stream"));
        hm.insert("Cache-Control", header_value("no-cache"));
        hm.insert("Connection", header_value("close"));
        if !parser.last_event_id().is_empty() {
            hm.insert("Last-Event-ID", header_value(parser.last_event_id()));
        }
        for (k, v) in &headers {
            hm.insert(k.as_str(), header_value(v.as_str()));
        }
        let client = transport::http_client::Client::builder()
            .redirect(true)
            .build();
        let sent: Vec<(String, String)> = headers.clone();
        let started = client
            .request(Method::GET, &url)
            .headers(&hm)
            .send_streaming()
            .await;
        match started {
            Ok(mut response) => {
                let status = response.status().as_u16();
                let content_type = response
                    .headers()
                    .get("content-type")
                    .map(|v| v.to_string())
                    .unwrap_or_default();
                if status != 200
                    || !content_type
                        .to_ascii_lowercase()
                        .starts_with("text/event-stream")
                {
                    // a failed stream is final: the page sees `error`, then the connection is closed
                    let _ = tx.send(Event::Error(format!("EventSource's response has a MIME type (\"{content_type}\") that is not \"text/event-stream\"")));
                    let _ = tx.send(Event::Close {
                        code: 1006,
                        reason: String::new(),
                        clean: false,
                    });
                    return;
                }
                let response_headers: Vec<(String, String)> = response
                    .headers()
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect();
                let _ = tx.send(Event::Open {
                    protocol: String::new(),
                    status,
                    request_headers: sent,
                    response_headers,
                });
                loop {
                    tokio::select! {
                        chunk = response.chunk() => match chunk {
                            Ok(Some(bytes)) => {
                                for m in parser.push(&bytes) {
                                    let _ = tx.send(Event::Sse { event: m.event_name, id: m.event_id, data: m.data });
                                }
                            }
                            // the stream ended or broke: reconnect
                            Ok(None) | Err(_) => break,
                        },
                        cmd = rx.recv() => match cmd {
                            Some(Cmd::Close(_)) | None => {
                                let _ = tx.send(Event::Close { code: 1005, reason: String::new(), clean: true });
                                return;
                            }
                            Some(_) => {}
                        },
                    }
                }
            }
            Err(e) => {
                let _ = tx.send(Event::Error(format!("EventSource failed: {e}")));
            }
        }
        // the connection was lost: the page sees `error` (readyState CONNECTING) and the stream is opened again later
        let _ = tx.send(Event::Error("reconnecting".into()));
        let delay = std::time::Duration::from_millis(parser.reconnect_delay_ms().min(60_000));
        tokio::select! {
            _ = tokio::time::sleep(delay) => {}
            cmd = rx.recv() => {
                if matches!(cmd, Some(Cmd::Close(_)) | None) {
                    let _ = tx.send(Event::Close { code: 1005, reason: String::new(), clean: true });
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn wait(live: &Live) -> Event {
        live.events
            .recv_timeout(Duration::from_secs(5))
            .expect("an event")
    }

    /// A one-connection echo server on a thread of its own: the handshake is `tokio-tungstenite`'s, the reply upper-cases.
    fn echo_server() -> std::net::SocketAddr {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (sock, _) = listener.accept().unwrap();
            sock.set_nonblocking(true).unwrap();
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async move {
                use futures_util::{SinkExt, StreamExt};
                let sock = tokio::net::TcpStream::from_std(sock).unwrap();
                let mut ws = tokio_tungstenite::accept_async(sock).await.unwrap();
                while let Some(Ok(m)) = ws.next().await {
                    if let tokio_tungstenite::tungstenite::Message::Text(t) = m {
                        let _ = ws
                            .send(tokio_tungstenite::tungstenite::Message::Text(
                                t.to_uppercase().into(),
                            ))
                            .await;
                    }
                }
            });
        });
        addr
    }

    #[test]
    fn a_websocket_opens_echoes_and_closes() {
        let addr = echo_server();
        let live = spawn_websocket(
            format!("ws://{addr}/echo"),
            vec![],
            vec![("Origin".into(), "http://page.test".into())],
        );
        match wait(&live) {
            Event::Open {
                status,
                request_headers,
                ..
            } => {
                assert_eq!(status, 101);
                assert!(request_headers
                    .iter()
                    .any(|(k, v)| k == "origin" && v == "http://page.test"));
            }
            other => panic!("expected Open, got {other:?}"),
        }
        live.commands.send(Cmd::Text("hello".into())).unwrap();
        assert!(matches!(wait(&live), Event::Sent { text: true, .. }));
        assert!(matches!(wait(&live), Event::Text(t) if t == "HELLO"));
        live.commands
            .send(Cmd::Close(Some((1000, "bye".into()))))
            .unwrap();
        assert!(matches!(wait(&live), Event::Close { .. }));
    }

    #[test]
    fn closing_a_websocket_that_is_still_connecting_ends_it() {
        // a server that accepts and never answers the upgrade
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let _held = listener.accept();
            std::thread::sleep(Duration::from_secs(10));
        });
        let live = spawn_websocket(format!("ws://{addr}/"), vec![], vec![]);
        std::thread::sleep(Duration::from_millis(200));
        live.commands.send(Cmd::Close(None)).unwrap();
        assert!(matches!(wait(&live), Event::Error(_)));
        assert!(matches!(
            wait(&live),
            Event::Close {
                code: 1006,
                clean: false,
                ..
            }
        ));
    }

    #[test]
    fn a_websocket_to_nothing_reports_an_error_then_a_close() {
        let live = spawn_websocket("ws://127.0.0.1:1/none".into(), vec![], vec![]);
        assert!(matches!(wait(&live), Event::Error(_)));
        assert!(matches!(
            wait(&live),
            Event::Close {
                code: 1006,
                clean: false,
                ..
            }
        ));
    }
}
