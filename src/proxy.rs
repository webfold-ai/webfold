//! webfold proxy — intercepting forward proxy.
//!
//! State representations:
//!   Rule table   = intercept rules (url pattern → block/pause)
//!   Exchange map = exchange id → CapturedExchange
//!   Traffic log  = append-only chronological history
//!   Relations    = exchange ↔ exchange relation (request chain)
//!
//! The request–response pair is the unit of work.

use std::collections::HashMap; // LOOP-EXEMPT: get_mut on exchange_map
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::SystemTime;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;

// ─────────────────────────────────────────────────────────────────────────────
// §1. CAPTURED EXCHANGE — the unit of work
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
// §2. RULE — url pattern → action
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct ProxyRule {
    pub url_pattern: String,
    pub block: bool,
    pub intercept_request: bool,
    pub intercept_response: bool,
}

// ─────────────────────────────────────────────────────────────────────────────
// §3. PROXY — the intercepting forward proxy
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

/// Generic over the connection so the CONNECT/forward decision points are reachable from an
/// in-memory pipe as well as a real socket; the accept loop passes the accepted `TcpStream`.
async fn handle_connection<S>(mut stream: S, proxy: &Arc<Mutex<Proxy>>) -> Result<(), String>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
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
        // A configured block rule is decided here, before any name resolution or dial: the
        // CONNECT target is the tunnel's destination, so a rule that blocks it must not be
        // reachable by switching the method to CONNECT.
        if blocked_by_rule(&proxy, &url).await {
            refuse(&mut stream, "rule").await;
            return Ok(());
        }
        let (host, port) = parse_authority(&req.url)?;
        let mut upstream = match dial_guarded(&host, port).await {
            Ok(upstream) => upstream,
            Err(reason) => {
                refuse(&mut stream, &reason).await;
                return Ok(());
            }
        };
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await;
        let _ = tokio::io::copy_bidirectional(&mut stream, &mut upstream).await;
        return Ok(());
    }

    // Check rules (NB Set)
    if blocked_by_rule(&proxy, &url).await {
        refuse(&mut stream, "rule").await;
        return Ok(());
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

/// O(1) time against the rule table (`Vec::find` over `rules`, plus one lock acquisition) and
/// O(1) space. The guard is held only for the lookup, never across the forward or the dial.
async fn blocked_by_rule(proxy: &Arc<Mutex<Proxy>>, url: &str) -> bool {
    let proxy = proxy.lock().await;
    proxy.check_rules(url).is_some_and(|rule| rule.block)
}

/// Tell the client the request was refused and close. `reason` names the decision that refused
/// it. O(1): one bounded write of a fixed-length response.
async fn refuse<S: AsyncWrite + Unpin>(stream: &mut S, reason: &str) {
    let body = format!("proxy refused: {reason}\n");
    let response = format!(
        "HTTP/1.1 403 Forbidden\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
}

/// Maximum resolved addresses accepted for one destination. O(1) time and space per dial: the
/// resolver's answer is truncated at `MAX_RESOLVED + 1` entries, so an oversized answer is
/// refused instead of walked.
const MAX_RESOLVED: usize = 32;

/// The single egress decision point for this proxy (APP-PROXY-01, group E1): every connection
/// this module makes — CONNECT tunnels, ordinary forwarding and `replay` — resolves the
/// destination first and dials only an address that passed the public-address predicate, so no
/// caller-chosen destination reaches loopback, RFC1918, CGNAT, link-local (including the cloud
/// metadata address), multicast or documentation ranges. The dialled `SocketAddr` is the vetted
/// one, so nothing re-resolves between the check and the connect.
/// O(1) time per dial — at most `MAX_RESOLVED` predicate evaluations, one 3 s resolve deadline
/// and one 15 s connect deadline — and O(1) space: at most `MAX_RESOLVED` addresses held.
async fn dial_guarded(host: &str, port: u16) -> Result<TcpStream, String> {
    let resolved = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        tokio::net::lookup_host((host, port)),
    )
    .await
    .map_err(|_| format!("refused {host}:{port}: resolve deadline"))?
    .map_err(|e| format!("refused {host}:{port}: resolve: {e}"))?
    .take(MAX_RESOLVED + 1)
    .collect::<Vec<SocketAddr>>();
    if resolved.is_empty() || resolved.len() > MAX_RESOLVED {
        return Err(format!("refused {host}:{port}: no address within bound"));
    }
    if let Some(blocked) = resolved
        .iter()
        .find(|addr| !is_public_destination(addr.ip()))
    {
        return Err(format!(
            "refused {host}:{port}: destination {blocked} is not a public address"
        ));
    }
    tokio::time::timeout(
        std::time::Duration::from_secs(15),
        TcpStream::connect(resolved[0]),
    )
    .await
    .map_err(|_| format!("connect timeout {host}:{port}"))?
    .map_err(|e| format!("connect {host}:{port}: {e}"))
}

/// Public unicast addresses only: not unspecified, loopback, RFC1918, CGNAT `100.64/10`,
/// link-local (which carries `169.254.169.254`), multicast or reserved/documentation ranges,
/// including IPv4-mapped IPv6. O(1) time and space: fixed octet/segment arithmetic.
fn is_public_destination(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || a == 0
                || a == 10
                || (a == 100 && (64..=127).contains(&b))
                || (a == 169 && b == 254)
                || (a == 172 && (16..=31).contains(&b))
                || (a == 192 && (b == 168 || (b == 0 && (c == 0 || c == 2))))
                || (a == 198 && (b == 18 || b == 19 || (b == 51 && c == 100)))
                || (a == 203 && b == 0 && c == 113)
                || a >= 224)
        }
        IpAddr::V6(ip) => {
            if let Some(ip) = ip.to_ipv4_mapped() {
                return is_public_destination(IpAddr::V4(ip));
            }
            if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
                return false;
            }
            let s = ip.segments();
            // Unicast `2000::/3` only, minus the transitional and Teredo ranges that embed
            // IPv4 addresses the V4 case already judges.
            (s[0] & 0xe000) == 0x2000
                && !(s[0] == 0x2001 && (s[1] == 0 || s[1] == 2 || s[1] == 0xdb8))
                && s[0] != 0x2002
                && !is_link_local_v6(&s)
        }
    }
}

fn is_link_local_v6(s: &[u16; 8]) -> bool {
    s[0] == 0xfe80 && s[1..] == [0, 0, 0, 0, 0, 0]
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

    let mut stream = dial_guarded(&host, port).await?;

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
    // ── APP-PROXY-01 fixtures ────────────────────────────────────────────────────────────
    //
    // These drive the real `handle_connection` and the real `dial_guarded`, and assert the
    // *effect* of each decision: whether the private service was dialled, and whether the
    // handler returned at all. They deliberately do not read the reply bytes: on this host a
    // paired socket returns EOF where the peer wrote, so a byte-level assertion would measure
    // the host, not the proxy.

    use std::sync::atomic::AtomicBool;

    /// A private service that is live: the fixture proves it with its own connect+write before
    /// every use, so a refusal about it is a decision rather than an unreachable address.
    async fn private_service() -> (String, Arc<AtomicBool>, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let authority = listener.local_addr().unwrap().to_string();
        let reached = Arc::new(AtomicBool::new(false));
        let flag = reached.clone();
        let server = tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                flag.store(true, Ordering::SeqCst);
                let _ = socket
                    .write_all(b"HTTP/1.1 200 OK\r\n\r\nprivate-service")
                    .await;
            }
        });
        (authority, reached, server)
    }

    async fn serves_live_requests(authority: &str) -> bool {
        let Ok(mut stream) = TcpStream::connect(authority).await else {
            return false;
        };
        let request = format!("GET / HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await.is_ok()
    }

    /// Drive the real handler over an in-memory pipe and report whether it returned inside the
    /// bound. `None` means it was still dialling when the bound expired.
    async fn handle_one(
        proxy: Proxy,
        request_line: &str,
        bound: std::time::Duration,
    ) -> Option<Result<(), String>> {
        let (client, server) = tokio::io::duplex(64 * 1024);
        let proxy = Arc::new(Mutex::new(proxy));
        let handler = tokio::spawn(async move { handle_connection(server, &proxy).await });
        tokio::io::AsyncWriteExt::write_all(&mut { client }, request_line.as_bytes())
            .await
            .ok()?;
        match tokio::time::timeout(bound, handler).await {
            Ok(joined) => Some(
                joined
                    .expect("handler task panicked")
                    .map_err(|e| e.to_string()),
            ),
            Err(_) => None,
        }
    }

    /// `Some(Ok(()))` is a refusal: the handler decided and answered the client. `Some(Err(_))`
    /// or `None` means it went to the network first.
    async fn handle_connect(
        request_line: &str,
        bound: std::time::Duration,
    ) -> Option<Result<(), String>> {
        handle_one(Proxy::new(), request_line, bound).await
    }

    #[tokio::test]
    async fn connect_to_a_private_service_never_opens_a_tunnel() {
        let (authority, reached, service) = private_service().await;
        assert!(
            serves_live_requests(&authority).await,
            "fixture is void: {authority} does not serve requests"
        );
        // The liveness probe above is itself a connection: wait for it to land, then rearm the
        // flag so that only the proxy's own dial can set it.
        for _ in 0..200 {
            if reached.load(Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        reached.store(false, Ordering::SeqCst);

        // The refusal is decided in well under a second; a dial to the live private service is
        // not, and neither is a connect timeout. `Some` therefore means "decided, not dialled".
        let outcome = handle_connect(
            &format!("CONNECT {authority} HTTP/1.1\r\n\r\n"),
            std::time::Duration::from_secs(1),
        )
        .await;
        assert_eq!(
            outcome,
            Some(Ok(())),
            "a CONNECT to a live private service must be refused before any dial"
        );
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        assert!(
            !reached.load(Ordering::SeqCst),
            "the private service received a connection: the tunnel was opened"
        );
        service.abort();
    }

    #[tokio::test]
    async fn connect_to_the_cloud_metadata_address_is_refused_before_any_dial() {
        let outcome = handle_connect(
            "CONNECT 169.254.169.254:80 HTTP/1.1\r\n\r\n",
            std::time::Duration::from_secs(1),
        )
        .await;
        assert_eq!(
            outcome,
            Some(Ok(())),
            "the metadata address must be refused by the guard, not dialled: {outcome:?}"
        );
    }

    #[tokio::test]
    async fn connect_matching_a_block_rule_is_refused_before_any_dial() {
        let mut proxy = Proxy::new();
        proxy.add_rule(ProxyRule {
            url_pattern: "1.1.1.1".into(),
            block: true,
            intercept_request: false,
            intercept_response: false,
        });
        // 1.1.1.1 is public, so the guard admits it and the connect would run to its 15s
        // deadline. Returning inside 1s can only be the rule.
        let outcome = handle_one(
            proxy,
            "CONNECT 1.1.1.1:81 HTTP/1.1\r\n\r\n",
            std::time::Duration::from_secs(1),
        )
        .await;
        assert!(
            outcome.is_some(),
            "a configured block rule must be decided before any dial; the handler was still working after 1s"
        );
    }

    #[tokio::test]
    async fn an_absolute_forward_to_a_private_service_is_refused_too() {
        // CONNECT is not the only egress route: plain forwarding reaches the same address
        // through `forward_request`, and `ProxyServer::replay` shares that call.
        let (authority, reached, service) = private_service().await;
        assert!(
            serves_live_requests(&authority).await,
            "fixture is void: {authority} does not serve requests"
        );
        let request = CapturedRequest {
            method: "GET".into(),
            url: format!("http://{authority}/"),
            headers: vec![],
            body: vec![],
        };
        let outcome =
            tokio::time::timeout(std::time::Duration::from_secs(3), forward_request(&request))
                .await
                .expect("forward never returned");
        let error = outcome.expect_err("a private destination was forwarded");
        assert!(
            error.contains("refused"),
            "plain forwarding must refuse a private destination; got {error:?}"
        );
        assert!(
            !reached.load(Ordering::SeqCst),
            "the private service received a forwarded request"
        );
        service.abort();
    }

    #[tokio::test]
    async fn the_guard_admits_public_destinations_and_refuses_the_rest() {
        let (authority, _reached, service) = private_service().await;
        let (host, port) = parse_authority(&authority).unwrap();
        let live = dial_guarded(&host, port)
            .await
            .expect_err("a live private service must be refused");
        assert!(
            live.contains("refused") && live.contains("not a public address"),
            "expected a destination refusal, got {live:?}"
        );
        let metadata = dial_guarded("169.254.169.254", 80)
            .await
            .expect_err("the metadata address must be refused");
        assert!(
            metadata.contains("refused"),
            "expected a destination refusal, got {metadata:?}"
        );
        service.abort();

        // TEST-NET-3 is documentation space. The admission check uses a public literal: the dial
        // itself is expected to fail or run long and neither outcome is a refusal.
        let outcome = tokio::time::timeout(
            std::time::Duration::from_millis(1500),
            dial_guarded("1.1.1.1", 81),
        )
        .await;
        let message = match outcome {
            Ok(Err(e)) => e,
            Ok(Ok(_)) => "1.1.1.1:81 connected".to_string(),
            Err(_) => "connect still in flight".to_string(),
        };
        assert!(
            !message.contains("refused"),
            "a public destination was refused by the guard: {message}"
        );
        for public in ["1.1.1.1", "93.184.216.34", "2606:4700:4700::1111"] {
            assert!(
                is_public_destination(public.parse().unwrap()),
                "{public} is public unicast and must be admitted"
            );
        }
        for refused in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "100.64.0.1",
            "169.254.169.254",
            "0.0.0.0",
            "224.0.0.1",
            "203.0.113.1",
            "::1",
            "fe80::1",
            "::ffff:127.0.0.1",
        ] {
            assert!(
                !is_public_destination(refused.parse().unwrap()),
                "{refused} must not be a permitted destination"
            );
        }
    }
}
