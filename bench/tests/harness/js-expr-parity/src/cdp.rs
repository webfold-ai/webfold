//! Minimal raw-CDP client and engine launcher shared (by copy) across the harness crates.
#![allow(dead_code)]
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::{Child, Command};
use tokio::time::{sleep, timeout, Instant};
use tokio_tungstenite::{connect_async, tungstenite::Message, MaybeTlsStream, WebSocketStream};

pub type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// GET a path over plain HTTP/1.1 and parse the body as JSON.
pub async fn http_json(port: u16, path: &str) -> Res<Value> {
    let mut s = TcpStream::connect(("127.0.0.1", port)).await?;
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").as_bytes()).await?;
    let mut buf = Vec::new();
    // Stop at Content-Length / the last chunk / EOF: some servers ignore `Connection: close`.
    timeout(Duration::from_secs(3), async {
        let mut tmp = [0u8; 8192];
        loop {
            let n = s.read(&mut tmp).await?;
            if n == 0 { break; }
            buf.extend_from_slice(&tmp[..n]);
            if let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&buf[..at]).to_ascii_lowercase();
                let have = buf.len() - at - 4;
                if let Some(cl) = head.split("content-length:").nth(1).and_then(|r| r.split("\r\n").next()).and_then(|v| v.trim().parse::<usize>().ok()) {
                    if have >= cl { break; }
                } else if head.contains("transfer-encoding: chunked") && buf.ends_with(b"0\r\n\r\n") { break; }
            }
        }
        Ok::<(), std::io::Error>(())
    }).await.map_err(|_| "http read timeout")??;
    let at = buf.windows(4).position(|w| w == b"\r\n\r\n").ok_or("no header end")?;
    let head = String::from_utf8_lossy(&buf[..at]).to_ascii_lowercase();
    let mut body = buf[at + 4..].to_vec();
    if head.contains("transfer-encoding: chunked") {
        let (mut out, mut rest) = (Vec::new(), &body[..]);
        while let Some(i) = rest.windows(2).position(|w| w == b"\r\n") {
            let n = usize::from_str_radix(String::from_utf8_lossy(&rest[..i]).trim(), 16)?;
            if n == 0 { break; }
            out.extend_from_slice(&rest[i + 2..i + 2 + n]);
            rest = &rest[i + 2 + n + 2..];
        }
        body = out;
    }
    Ok(serde_json::from_slice(&body)?)
}

/// A spawned engine; its whole process group is killed on `stop`.
pub struct Engine {
    child: Child,
    pub port: u16,
}

impl Engine {
    pub fn spawn(cmd: &[String], port: u16) -> Res<Engine> {
        Self::spawn_env(cmd, port, &[])
    }
    pub fn spawn_env(cmd: &[String], port: u16, env: &[(&str, &str)]) -> Res<Engine> {
        let mut c = Command::new(&cmd[0]);
        c.envs(env.iter().copied()).args(&cmd[1..]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).kill_on_drop(true).process_group(0);
        Ok(Engine { child: c.spawn()?, port })
    }
    /// Wait for /json/version and return the browser websocket URL.
    pub async fn ws_url(&self) -> Res<String> {
        for _ in 0..300 {
            if let Ok(v) = http_json(self.port, "/json/version").await {
                if let Some(u) = v["webSocketDebuggerUrl"].as_str() {
                    return Ok(u.to_string());
                }
            }
            sleep(Duration::from_millis(50)).await;
        }
        Err("engine did not publish /json/version".into())
    }
    pub async fn stop(mut self) {
        if let Some(pid) = self.child.id() {
            let _ = Command::new("kill").args(["-KILL", "--", &format!("-{pid}")]).status().await;
        }
        let _ = self.child.kill().await;
    }
}

pub struct Cdp {
    ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
    n: u64,
}

impl Cdp {
    pub async fn connect(url: &str) -> Res<Cdp> {
        let (ws, _) = connect_async(url).await?;
        Ok(Cdp { ws, n: 0 })
    }

    /// Send one command and wait for the reply with the same id (events are skipped).
    pub async fn call_t(&mut self, method: &str, params: Value, session: Option<&str>, secs: f64) -> Res<Value> {
        self.n += 1;
        let id = self.n;
        let mut msg = json!({"id": id, "method": method, "params": params});
        if let Some(s) = session {
            msg["sessionId"] = json!(s);
        }
        self.ws.send(Message::Text(msg.to_string())).await?;
        let end = Instant::now() + Duration::from_secs_f64(secs);
        loop {
            let left = end.saturating_duration_since(Instant::now()).max(Duration::from_millis(10));
            let m = timeout(left, self.ws.next()).await.map_err(|_| format!("timeout waiting for {method}"))?;
            match m {
                Some(Ok(Message::Text(t))) => {
                    let v: Value = serde_json::from_str(&t)?;
                    if v["id"].as_u64() == Some(id) {
                        return Ok(v);
                    }
                }
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(e.into()),
                None => return Err("websocket closed".into()),
            }
        }
    }
    pub async fn call(&mut self, method: &str, params: Value, session: Option<&str>) -> Res<Value> {
        self.call_t(method, params, session, 15.0).await
    }

    /// Create a blank target and attach with a flat session; returns the sessionId.
    pub async fn new_page(&mut self) -> Res<String> {
        let t = self.call("Target.createTarget", json!({"url": "about:blank"}), None).await?;
        let tid = t["result"]["targetId"].as_str().ok_or("no targetId")?.to_string();
        let a = self.call("Target.attachToTarget", json!({"targetId": tid, "flatten": true}), None).await?;
        Ok(a["result"]["sessionId"].as_str().ok_or("no sessionId")?.to_string())
    }
}

impl Engine {
    /// Browser websocket URL of an engine that is already listening on `port`.
    pub async fn ws_url_for(port: u16) -> Res<String> {
        for _ in 0..300 {
            if let Ok(v) = http_json(port, "/json/version").await {
                if let Some(u) = v["webSocketDebuggerUrl"].as_str() {
                    return Ok(u.to_string());
                }
            }
            sleep(Duration::from_millis(50)).await;
        }
        Err("engine did not publish /json/version".into())
    }
}
