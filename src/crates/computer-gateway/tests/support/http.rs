//! The Fixture-independent half of the gateway test support: wait helper, tiny HTTP client, and the
//! WebSocket-to-RFB adapter. One file, included by `computer-gateway`'s `tests/support` and by
//! `computer-oci`'s `tests/gw`, which put different backends behind the same gateway.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::{Fixture, ORIGIN, TENANT};
use computer_display::client::RfbClient;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;

pub async fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(15);
    while Instant::now() < end {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("timed out waiting for {what}");
}

// ---- HTTP ------------------------------------------------------------------------------------

pub struct Resp {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Resp {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&self.body) }))
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

pub async fn http(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> Resp {
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: gateway\r\nConnection: close\r\n");
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(b) = body {
        req.push_str(&format!("Content-Length: {}\r\n", b.len()));
    }
    req.push_str("\r\n");
    let mut bytes = req.into_bytes();
    if let Some(b) = body {
        bytes.extend_from_slice(b);
    }
    raw_http(addr, &bytes).await
}

pub async fn raw_http(addr: SocketAddr, request: &[u8]) -> Resp {
    let mut s = TcpStream::connect(addr).await.unwrap();
    let _ = s.write_all(request).await;
    let mut buf = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(10), s.read_to_end(&mut buf)).await;
    parse_response(&buf)
}

pub fn parse_response(buf: &[u8]) -> Resp {
    let split = buf.windows(4).position(|w| w == b"\r\n\r\n");
    let (head, body) = match split {
        Some(i) => (&buf[..i], buf[i + 4..].to_vec()),
        None => (buf, Vec::new()),
    };
    let head = String::from_utf8_lossy(head).into_owned();
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    Resp {
        status,
        headers,
        body,
    }
}

// ---- WebSocket / RFB -------------------------------------------------------------------------

pub type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;

pub fn stream_url(addr: SocketAddr, id: &str, token: &str) -> String {
    format!("ws://{addr}/v1/computers/{id}/stream?token={token}")
}

pub async fn ws_connect(
    addr: SocketAddr,
    id: &str,
    token: &str,
    tenant: Option<&str>,
    origin: Option<&str>,
) -> Result<Ws, tokio_tungstenite::tungstenite::Error> {
    let mut req = stream_url(addr, id, token).into_client_request().unwrap();
    let h = req.headers_mut();
    if let Some(t) = tenant {
        h.insert("x-ptyktos-tenant", t.parse().unwrap());
    }
    if let Some(o) = origin {
        h.insert("origin", o.parse().unwrap());
    }
    h.insert("sec-websocket-protocol", "binary".parse().unwrap());
    let cfg = WebSocketConfig::default();
    let (ws, _resp) = tokio_tungstenite::connect_async_with_config(req, Some(cfg), false).await?;
    Ok(ws)
}

pub async fn ws_ok(f: &Fixture, id: &str, token: &str) -> Ws {
    ws_connect(f.addr, id, token, Some(TENANT), Some(ORIGIN))
        .await
        .unwrap()
}

/// What the server said when it closed the socket.
pub type CloseInfo = Arc<Mutex<Option<(u16, String)>>>;

/// Turns a WebSocket into a plain byte stream for [`RfbClient`], remembering the close frame.
pub fn ws_to_stream(ws: Ws) -> (DuplexStream, CloseInfo) {
    let (a, b) = duplex(1 << 20);
    let (mut tx, mut rx) = ws.split();
    let (mut br, mut bw) = tokio::io::split(b);
    let close: CloseInfo = Arc::new(Mutex::new(None));
    let c2 = close.clone();
    tokio::spawn(async move {
        while let Some(Ok(m)) = rx.next().await {
            match m {
                Message::Binary(d) => {
                    if bw.write_all(&d).await.is_err() {
                        break;
                    }
                }
                Message::Close(f) => {
                    *c2.lock().unwrap() = Some(
                        f.map(|f| (u16::from(f.code), f.reason.to_string()))
                            .unwrap_or((1005, String::new())),
                    );
                    break;
                }
                _ => {}
            }
        }
        let _ = bw.shutdown().await;
    });
    tokio::spawn(async move {
        let mut buf = vec![0u8; 8192];
        loop {
            match br.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if tx.send(Message::Binary(buf[..n].to_vec())).await.is_err() {
                        break;
                    }
                }
            }
        }
        let _ = tx.close().await;
    });
    (a, close)
}

pub async fn rfb_client(ws: Ws) -> (RfbClient<DuplexStream>, CloseInfo) {
    let (s, close) = ws_to_stream(ws);
    let c = tokio::time::timeout(
        Duration::from_secs(10),
        RfbClient::connect(s, "RFB 003.008\n"),
    )
    .await
    .expect("RFB handshake timed out")
    .unwrap();
    (c, close)
}

/// Requests updates until `pred(client)` holds or the deadline passes.
pub async fn until_pixels(
    c: &mut RfbClient<DuplexStream>,
    what: &str,
    mut pred: impl FnMut(&RfbClient<DuplexStream>) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(15);
    let (w, h) = (c.width, c.height);
    c.request(false, computer_display::Rect::full(w, h))
        .await
        .unwrap();
    loop {
        if let Ok(r) = tokio::time::timeout(Duration::from_millis(400), c.read_update()).await {
            r.unwrap();
            if pred(c) {
                return;
            }
            c.request(true, computer_display::Rect::full(w, h))
                .await
                .unwrap();
        } else {
            c.request(true, computer_display::Rect::full(w, h))
                .await
                .unwrap();
        }
        assert!(Instant::now() < end, "timed out waiting for pixels: {what}");
    }
}

/// BGR of 0xRRGGBB.
pub fn bgr(rgb: u32) -> [u8; 3] {
    [
        (rgb & 0xff) as u8,
        ((rgb >> 8) & 0xff) as u8,
        ((rgb >> 16) & 0xff) as u8,
    ]
}

pub fn gone(pid: u32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Err(_) => true,
        Ok(s) => s
            .rsplit_once(')')
            .is_some_and(|(_, r)| r.trim_start().starts_with('Z')),
    }
}
