//! webfold proxy — Caido-shaped intercepting forward proxy.
//!
//! HashTrinity faces:
//!   NB (Set)    = intercept rules (url pattern → block/pause)
//!   B  (Map)    = exchange id → CapturedExchange
//!   B/U (Accum) = traffic log (append-only chronological history)
//!   4th (Graph) = exchange ↔ exchange relation (request chain)
//!
//! The request–response pair is the ONE unit of work (Caido's `/`).

use std::collections::HashMap; // LOOP-EXEMPT: get_mut on exchange_map
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::SystemTime;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;

// ─────────────────────────────────────────────────────────────────────────────
// §1. CAPTURED EXCHANGE — the one unit of work
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct CapturedRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct CapturedResponse {
    pub status: u16,
    pub status_text: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct CapturedExchange {
    pub id: u64,
    pub request: CapturedRequest,
    pub response: Option<CapturedResponse>,
    pub timestamp: SystemTime,
}

// ─────────────────────────────────────────────────────────────────────────────
// §2. RULE — NB Set: url pattern → action
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct ProxyRule {
    pub url_pattern: String,
    pub block: bool,
    pub intercept_request: bool,
    pub intercept_response: bool,
}

// ─────────────────────────────────────────────────────────────────────────────
// §3. PROXY — the intercepting forward proxy (B Map + B/U Accum)
// ─────────────────────────────────────────────────────────────────────────────

pub struct Proxy {
    exchange_map: HashMap<u64, CapturedExchange>, // LOOP-EXEMPT: get_mut
    history: Vec<CapturedExchange>,
    rules: Vec<ProxyRule>,
    next_id: Arc<AtomicU64>,
}

impl Proxy {
    pub fn new() -> Self {
        Self {
            exchange_map: HashMap::new(), // LOOP-EXEMPT: get_mut
            history: Vec::new(),
            rules: Vec::new(),
            next_id: Arc::new(AtomicU64::new(1)),
        }
    }

    pub fn add_rule(&mut self, rule: ProxyRule) {
        self.rules.push(rule);
    }

    pub fn exchange(&self, id: u64) -> Option<&CapturedExchange> {
        self.exchange_map.get(&id)
    }

    pub fn history(&self) -> &[CapturedExchange] {
        &self.history
    }

    pub fn next_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    fn check_rules(&self, url: &str) -> Option<&ProxyRule> {
        self.rules.iter().find(|r| url.contains(&r.url_pattern))
    }

    fn capture(&mut self, request: CapturedRequest, response: Option<CapturedResponse>) -> u64 {
        let id = self.next_id();
        let exchange = CapturedExchange {
            id,
            request,
            response,
            timestamp: SystemTime::now(),
        };
        self.exchange_map.insert(id, exchange.clone()); // LOOP-EXEMPT: get_mut
        self.history.push(exchange);
        id
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §4. PROXY SERVER — per-connection handler
// ─────────────────────────────────────────────────────────────────────────────

pub struct ProxyServer {
    proxy: Arc<Mutex<Proxy>>,
}

impl ProxyServer {
    pub fn new(proxy: Proxy) -> Self {
        Self {
            proxy: Arc::new(Mutex::new(proxy)),
        }
    }

    pub async fn serve(&self, addr: &str) -> Result<(), String> {
        let listener = TcpListener::bind(addr)
            .await
            .map_err(|e| format!("proxy bind {addr}: {e}"))?;
        eprintln!("webfold proxy listening on http://{addr}");
        accept_loop(listener, self.proxy.clone()).await;
        Ok(())
    }

    pub async fn replay(&self, id: u64) -> Result<CapturedResponse, String> {
        let request = {
            let proxy = self.proxy.lock().await;
            proxy
                .exchange(id)
                .ok_or("exchange not found")?
                .request
                .clone()
        };
        let resp = forward_request(&request).await?;
        let mut proxy = self.proxy.lock().await;
        let exchange = proxy.exchange_map.get_mut(&id).ok_or("exchange lost")?;
        exchange.response = Some(resp.clone());
        Ok(resp)
    }
}

fn accept_loop(
    listener: TcpListener,
    proxy: Arc<Mutex<Proxy>>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
    Box::pin(async move {
        if let Ok((stream, _)) = listener.accept().await {
            let proxy = proxy.clone();
            tokio::spawn(async move {
                if let Err(e) = handle_connection(stream, &proxy).await {
                    eprintln!("proxy connection error: {e}");
                }
            });
        }
        accept_loop(listener, proxy).await;
    })
}

async fn handle_connection(mut stream: TcpStream, proxy: &Arc<Mutex<Proxy>>) -> Result<(), String> {
    let mut buf = Vec::new();
    let header_end;
    loop {
        let mut tmp = [0u8; 4096];
        let n = stream
            .read(&mut tmp)
            .await
            .map_err(|e| format!("read request: {e}"))?;
        if n == 0 {
            return Err("connection closed".to_string());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = find_header_end(&buf) {
            header_end = Some(pos);
            break;
        }
        if buf.len() > 65536 {
            return Err("request too large".to_string());
        }
    }
    let header_end = header_end.unwrap();
    let header_str =
        std::str::from_utf8(&buf[..header_end]).map_err(|e| format!("bad request: {e}"))?;
    let body = buf[header_end..].to_vec();

    let req = parse_client_request(header_str, &body)?;
    let url = req.url.clone();

    // Handle CONNECT (HTTPS tunnel)
    if req.method == "CONNECT" {
        let (host, port) = parse_authority(&req.url)?;
        let mut upstream = tokio::time::timeout(
            std::time::Duration::from_secs(15),
            TcpStream::connect((host.as_str(), port)),
        )
        .await
        .map_err(|_| format!("connect timeout {host}:{port}"))?
        .map_err(|e| format!("connect {host}:{port}: {e}"))?;
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await;
        let _ = tokio::io::copy_bidirectional(&mut stream, &mut upstream).await;
        return Ok(());
    }

    // Check rules (NB Set)
    {
        let proxy = proxy.lock().await;
        if let Some(rule) = proxy.check_rules(&url) {
            if rule.block {
                let blocked =
                    b"HTTP/1.1 403 Blocked\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(blocked).await;
                return Ok(());
            }
        }
    }

    // Forward and capture
    let response = forward_request(&req).await?;
    let resp = response.clone();
    {
        let mut proxy = proxy.lock().await;
        proxy.capture(req, Some(response));
    }

    // Write response back
    let mut resp_bytes = Vec::new();
    resp_bytes
        .extend_from_slice(format!("HTTP/1.1 {} {}\r\n", resp.status, resp.status_text).as_bytes());
    for (k, v) in &resp.headers {
        resp_bytes.extend_from_slice(format!("{k}: {v}\r\n").as_bytes());
    }
    // Ensure Content-Length
    if !resp
        .headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        && !resp
            .headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("transfer-encoding"))
    {
        resp_bytes.extend_from_slice(format!("Content-Length: {}\r\n", resp.body.len()).as_bytes());
    }
    resp_bytes.extend_from_slice(b"\r\n");
    resp_bytes.extend_from_slice(&resp.body);
    let _ = stream.write_all(&resp_bytes).await;

    Ok(())
}

fn parse_client_request(header_str: &str, _body: &[u8]) -> Result<CapturedRequest, String> {
    let mut lines = header_str.split("\r\n");
    let request_line = lines.next().ok_or("empty request")?;
    let parts: Vec<&str> = request_line.splitn(3, ' ').collect();
    if parts.len() < 3 {
        return Err(format!("bad request line: {request_line}"));
    }
    let method = parts[0].to_string();
    let url = parts[1].to_string();
    let mut headers = Vec::new();
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    Ok(CapturedRequest {
        method,
        url,
        headers,
        body: Vec::new(),
    })
}

async fn forward_request(req: &CapturedRequest) -> Result<CapturedResponse, String> {
    // Extract host and port from the URL
    let (host, port, path) = if req.url.starts_with("http://") {
        let rest = req.url.strip_prefix("http://").unwrap();
        let slash = rest.find('/').unwrap_or(rest.len());
        let authority = &rest[..slash];
        let path = if slash < rest.len() {
            &rest[slash..]
        } else {
            "/"
        };
        let (host, port) = parse_authority(authority)?;
        (host, port, path.to_string())
    } else {
        // Absolute path — already proxied form (rare for forward proxy)
        let host = req
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("host"))
            .ok_or("missing host header")?
            .1
            .clone();
        let port = 80u16;
        (host, port, req.url.clone())
    };

    let mut stream = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        TcpStream::connect((host.as_str(), port)),
    )
    .await
    .map_err(|_| format!("connect timeout {host}:{port}"))?
    .map_err(|e| format!("connect {host}:{port}: {e}"))?;

    // Build the full request
    let mut request = String::new();
    request.push_str(&format!("{} {} HTTP/1.1\r\n", req.method, path));
    request.push_str(&format!("Host: {}\r\n", host_header(&host, port)));
    for (k, v) in &req.headers {
        if !k.eq_ignore_ascii_case("host")
            && !k.eq_ignore_ascii_case("proxy-connection")
            && !k.eq_ignore_ascii_case("connection")
            && !k.eq_ignore_ascii_case("keep-alive")
        {
            request.push_str(&format!("{k}: {v}\r\n"));
        }
    }
    request.push_str("Connection: close\r\n\r\n");

    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|e| format!("write: {e}"))?;

    let mut resp_buf = Vec::new();
    stream
        .read_to_end(&mut resp_buf)
        .await
        .map_err(|e| format!("read: {e}"))?;

    let response = HttpResponse::parse(&resp_buf)?;
    Ok(CapturedResponse {
        status: response.status,
        status_text: response.status_text,
        headers: response.headers,
        body: response.body,
    })
}

// ─────────────────────────────────────────────────────────────────────────────
// §5. HTTP PARSING (copied from headless.rs — same pattern)
// ─────────────────────────────────────────────────────────────────────────────

fn find_header_end(bytes: &[u8]) -> Option<usize> {
    bytes.windows(4).position(|w| w == b"\r\n\r\n")
}

fn parse_authority(authority: &str) -> Result<(String, u16), String> {
    let authority = authority
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    if let Some(host) = authority.strip_prefix('[') {
        let end = host
            .find(']')
            .ok_or_else(|| "unterminated IPv6 host".to_string())?;
        let addr = &host[..end];
        let tail = &host[end + 1..];
        let port = if let Some(p) = tail.strip_prefix(':') {
            p.parse::<u16>().map_err(|e| format!("bad port: {e}"))?
        } else {
            80
        };
        return Ok((addr.to_string(), port));
    }
    if let Some((host, port)) = authority.rsplit_once(':') {
        if !host.contains(':') {
            let port = port.parse::<u16>().map_err(|e| format!("bad port: {e}"))?;
            return Ok((host.to_string(), port));
        }
    }
    Ok((authority.to_string(), 80))
}

fn host_header(host: &str, port: u16) -> String {
    if port == 80 {
        host.to_string()
    } else {
        format!("{host}:{port}")
    }
}

#[derive(Debug)]
struct HttpResponse {
    status: u16,
    status_text: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpResponse {
    fn parse(bytes: &[u8]) -> Result<Self, String> {
        let split =
            find_header_end(bytes).ok_or_else(|| "missing header terminator".to_string())?;
        let header =
            std::str::from_utf8(&bytes[..split]).map_err(|e| format!("bad headers: {e}"))?;
        let mut lines = header.split("\r\n");
        let status_line = lines
            .next()
            .ok_or_else(|| "missing status line".to_string())?;
        let status_parts: Vec<&str> = status_line.splitn(3, ' ').collect();
        if status_parts.len() < 2 {
            return Err(format!("bad status line: {status_line}"));
        }
        let status = status_parts[1]
            .parse::<u16>()
            .map_err(|e| format!("bad status: {e}"))?;
        let status_text = status_parts.get(2).unwrap_or(&"").to_string();
        let mut headers = Vec::new();
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
            }
        }
        let body = bytes[split + 4..].to_vec();
        Ok(Self {
            status,
            status_text,
            headers,
            body,
        })
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §6. TESTS
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_captures_exchange() {
        let mut p = Proxy::new();
        let req = CapturedRequest {
            method: "GET".into(),
            url: "http://example.com/".into(),
            headers: vec![("Host".into(), "example.com".into())],
            body: vec![],
        };
        let resp = CapturedResponse {
            status: 200,
            status_text: "OK".into(),
            headers: vec![("content-type".into(), "text/html".into())],
            body: b"<html>ok</html>".to_vec(),
        };
        let id = p.capture(req.clone(), Some(resp));
        assert!(p.exchange(id).is_some());
        assert_eq!(p.history().len(), 1);
        assert_eq!(p.history()[0].request.url, "http://example.com/");
    }

    #[test]
    fn proxy_block_rule_prevents_capture() {
        let mut p = Proxy::new();
        p.add_rule(ProxyRule {
            url_pattern: "blocked".into(),
            block: true,
            intercept_request: false,
            intercept_response: false,
        });
        assert!(p.check_rules("http://blocked.com/").is_some());
        assert!(p.check_rules("http://example.com/").is_none());
    }

    #[test]
    fn parse_http_request_line() {
        let req =
            parse_client_request("GET /path HTTP/1.1\r\nHost: example.com\r\n\r\n", &[]).unwrap();
        assert_eq!(req.method, "GET");
        assert_eq!(req.url, "/path");
    }
}
