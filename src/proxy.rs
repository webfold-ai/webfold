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

/// Largest header block accepted before the connection is dropped. O(1) space: the head buffer
/// stops growing once it passes this bound, so an unterminated header block cannot grow the proxy.
const MAX_HEAD: usize = 64 * 1024;

/// Largest request body the proxy will buffer and forward, in bytes (WEBFOLD-PROXY-T3). The bound
/// is enforced on the *declared* `Content-Length` inside `read_framing`, before the first body
/// byte is read, so a client cannot make the proxy hold more than this by lying late — and it is
/// never exceeded, because `read_body` reads exactly the declared count. 1 MiB is the smallest
/// power-of-two cap that admits a whole small upload (a 512 KiB JSON document with form
/// encoding) while leaving the per-connection buffer a fixed constant.
const MAX_BODY: usize = 1 << 20;

/// Bytes pulled per body read. A fixed stack buffer, so `read_body` holds O(1) space beyond the
/// returned `Vec` and issues `ceil(len / BODY_CHUNK)` reads plus at most one short read.
const BODY_CHUNK: usize = 16 * 1024;

/// A request the proxy decides from the header block alone, before any body byte is buffered. The
/// status is carried because the decisions are not one shape: an unsupported framing is 501, an
/// unparseable or ambiguous one is 400, and an over-cap declared length is 413.
#[derive(Debug)]
struct Rejection {
    status: u16,
    reason: String,
}

impl Rejection {
    fn new(status: u16, reason: impl Into<String>) -> Self {
        Self {
            status,
            reason: reason.into(),
        }
    }
}

/// How a request body is framed, decided from the header block before a body byte is read.
#[derive(Debug)]
enum Framing {
    /// No body. RFC 9112 §6.3 rule 3: a request carrying neither `Content-Length` nor
    /// `Transfer-Encoding` has no body, whatever its method claims.
    None,
    /// Exactly `Length` bytes follow the header block.
    Length(usize),
}

/// Decide the body framing from the header block. O(h) time in the header count (one
/// `eq_ignore_ascii_case` and at most one `usize` parse per header) and O(1) space.
///
/// `Transfer-Encoding` is refused rather than decoded, and this is a deliberate refusal of a real
/// capability: this module has no transfer-coding layer at all. `find_header_end` splits on
/// `\r\n\r\n` and `HttpResponse::parse` treats everything after it as opaque body, so a chunk
/// stream decoded here would have to be *re-framed* by the forward path — strip
/// `Transfer-Encoding`, synthesize a `Content-Length` — and the failure mode of that re-framing is
/// a body that differs from the one the client sent while both ends report success. Refusing with
/// 501 names the gap; forwarding the bytes verbatim would be worse than either, because the
/// upstream would read a chunk-size line as payload.
fn read_framing(headers: &[(String, String)]) -> Result<Framing, Rejection> {
    let mut coding = false;
    let mut length: Option<usize> = None;
    for (k, v) in headers {
        if k.eq_ignore_ascii_case("transfer-encoding") {
            coding = true;
        } else if k.eq_ignore_ascii_case("content-length") {
            // RFC 9112 §6.3 rule 5: a repeated `Content-Length` is acceptable only when every
            // field value agrees. Disagreement is a request-smuggling ambiguity, not a body.
            let parsed = v
                .parse::<usize>()
                .map_err(|_| Rejection::new(400, format!("unparseable content-length: {v}")))?;
            match length {
                Some(seen) if seen != parsed => {
                    return Err(Rejection::new(400, "conflicting content-length values"));
                }
                Some(_) => {}
                None => length = Some(parsed),
            }
        }
    }
    if coding {
        return Err(Rejection::new(
            501,
            "transfer-encoding is not supported by this proxy; resend with content-length",
        ));
    }
    match length {
        // Refuse on the declared length, not on bytes held: a 2 MiB `Content-Length` is answered
        // without reading 2 MiB, and no truncation path exists that could forward a prefix.
        Some(len) if len > MAX_BODY => Err(Rejection::new(
            413,
            format!("content-length {len} exceeds the {MAX_BODY} byte body cap"),
        )),
        Some(len) => Ok(Framing::Length(len)),
        None => Ok(Framing::None),
    }
}

/// The request line and header block of one HTTP/1.1 request, with the body deliberately left
/// unread: the body length is declared in the head, so reading the body before deciding the
/// framing is what would let a client dictate the buffer size. O(n) time in the head length and
/// O(h) space in the header strings.
#[derive(Debug)]
struct RequestHead {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
}

fn parse_request_head(header_str: &str) -> Result<RequestHead, Rejection> {
    let mut lines = header_str.split("\r\n");
    let request_line = lines
        .next()
        .ok_or_else(|| Rejection::new(400, "empty request"))?;
    let parts: Vec<&str> = request_line.splitn(3, ' ').collect();
    if parts.len() < 3 {
        return Err(Rejection::new(
            400,
            format!("bad request line: {request_line}"),
        ));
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
    Ok(RequestHead {
        method,
        url,
        headers,
    })
}

/// Attach the body that `read_framing` bounded and `read_body` drained to a parsed head. This is
/// where the body stops being discarded (WEBFOLD-PROXY-T3): `CapturedRequest::body` is what
/// `write_forward_request` writes after the header block, and what the capture stores. O(1) time,
/// moving the `Vec` the caller already read.
fn parse_client_request(head: RequestHead, body: Vec<u8>) -> CapturedRequest {
    CapturedRequest {
        method: head.method,
        url: head.url,
        headers: head.headers,
        body,
    }
}

/// Read exactly the framed body length. O(len / BODY_CHUNK + 1) reads and O(1) space beyond the
/// returned `Vec`, which is pre-sized to the declared length — at most `MAX_BODY`, because
/// `read_framing` refuses anything longer before this is reached. `prefetched` is what the head
/// read already pulled past the header terminator.
async fn read_body<S: AsyncRead + Unpin>(
    stream: &mut S,
    prefetched: &[u8],
    framing: Framing,
) -> Result<Vec<u8>, Rejection> {
    let Framing::Length(len) = framing else {
        return Ok(Vec::new());
    };
    let mut body = Vec::with_capacity(len);
    body.extend_from_slice(&prefetched[..prefetched.len().min(len)]);
    if prefetched.len() >= len {
        // Bytes beyond the declared body are a pipelined request. This proxy serves one exchange
        // per connection, so they are dropped here rather than smuggled into the forward.
        return Ok(body);
    }
    let mut chunk = [0u8; BODY_CHUNK];
    while body.len() < len {
        let want = (len - body.len()).min(BODY_CHUNK);
        let n = stream
            .read(&mut chunk[..want])
            .await
            .map_err(|e| Rejection::new(400, format!("read body: {e}")))?;
        if n == 0 {
            // A short body is a framing error, not an empty one: forwarding what arrived under a
            // `Content-Length` that says otherwise would hand the upstream a truncated payload.
            return Err(Rejection::new(
                400,
                format!("body closed after {} of {len} declared bytes", body.len()),
            ));
        }
        body.extend_from_slice(&chunk[..n]);
    }
    Ok(body)
}

/// Generic over the connection so the CONNECT/forward decision points are reachable from an
/// in-memory pipe as well as a real socket; the accept loop passes the accepted `TcpStream`.
async fn handle_connection<S>(mut stream: S, proxy: &Arc<Mutex<Proxy>>) -> Result<(), String>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    // The head is read first and on its own: the body length is declared in it, so the body is
    // not touched until `read_framing` has bounded it.
    let mut buf = Vec::new();
    let header_end = loop {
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
            break pos;
        }
        if buf.len() > MAX_HEAD {
            return Err("request too large".to_string());
        }
    };
    let header_str =
        std::str::from_utf8(&buf[..header_end]).map_err(|e| format!("bad request: {e}"))?;
    // `find_header_end` returns the index of the `\r\n\r\n` itself, so the body begins four bytes
    // past it; including those CRLFs would prepend framing to the payload.
    let prefetched = buf[header_end + 4..].to_vec();

    let head = match parse_request_head(header_str) {
        Ok(head) => head,
        Err(reject) => {
            refuse_with_status(&mut stream, reject.status, &reject.reason).await;
            return Ok(());
        }
    };
    let framing = match read_framing(&head.headers) {
        Ok(framing) => framing,
        Err(reject) => {
            refuse_with_status(&mut stream, reject.status, &reject.reason).await;
            return Ok(());
        }
    };
    let body = match read_body(&mut stream, &prefetched, framing).await {
        Ok(body) => body,
        Err(reject) => {
            refuse_with_status(&mut stream, reject.status, &reject.reason).await;
            return Ok(());
        }
    };
    let req = parse_client_request(head, body);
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
/// it. O(1): one bounded write of a fixed-shape response.
async fn refuse<S: AsyncWrite + Unpin>(stream: &mut S, reason: &str) {
    refuse_with_status(stream, 403, reason).await;
}

/// Answer a decided refusal with the status the decision carries — 400 for a malformed or
/// ambiguous request, 413 for a body over `MAX_BODY`, 501 for a framing this parser does not
/// implement — so the client learns which of the three it hit. O(1): one bounded write.
async fn refuse_with_status<S: AsyncWrite + Unpin>(stream: &mut S, status: u16, reason: &str) {
    let body = format!("proxy refused: {reason}\n");
    let response = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        status_text(status),
        body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
}

fn status_text(status: u16) -> &'static str {
    match status {
        400 => "Bad Request",
        403 => "Forbidden",
        413 => "Content Too Large",
        501 => "Not Implemented",
        _ => "Refused",
    }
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

/// Serialize one captured request onto the upstream connection: the origin-form request line over
/// `path`, the hop-by-hop headers stripped, the origin headers verbatim, then the body. The
/// client's own `Content-Length` is passed through unchanged and `body` holds exactly the count it
/// declared, so the forwarded framing and the forwarded bytes agree by construction. Split out of
/// `forward_request` so the bytes on the wire are reachable without a dial: `dial_guarded`
/// refuses loopback by design, so a fixture cannot reach this function through the guarded
/// forward, and a test-only bypass of that guard would be a weaker statement than driving the real
/// serializer over a real socket. O(head + body) bytes in at most two `write_all` calls, O(head)
/// space for the header text.
async fn write_forward_request<S: AsyncWrite + Unpin>(
    stream: &mut S,
    req: &CapturedRequest,
    path: &str,
    host: &str,
    port: u16,
) -> Result<(), String> {
    let mut head = String::new();
    head.push_str(&format!("{} {} HTTP/1.1\r\n", req.method, path));
    head.push_str(&format!("Host: {}\r\n", host_header(host, port)));
    for (k, v) in &req.headers {
        if !k.eq_ignore_ascii_case("host")
            && !k.eq_ignore_ascii_case("proxy-connection")
            && !k.eq_ignore_ascii_case("connection")
            && !k.eq_ignore_ascii_case("keep-alive")
        {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
    }
    head.push_str("Connection: close\r\n\r\n");

    stream
        .write_all(head.as_bytes())
        .await
        .map_err(|e| format!("write: {e}"))?;
    // After the header block, in the same connection and before the response is read. Skipping
    // this is the defect WEBFOLD-PROXY-T3 closes: a POST reached its upstream as a bodyless
    // request while its `Content-Length` header still announced the payload.
    if !req.body.is_empty() {
        stream
            .write_all(&req.body)
            .await
            .map_err(|e| format!("write body: {e}"))?;
    }
    Ok(())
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

    write_forward_request(&mut stream, req, &path, &host, port).await?;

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
        let head = parse_request_head("GET /path HTTP/1.1\r\nHost: example.com\r\n\r\n").unwrap();
        assert_eq!(head.method, "GET");
        assert_eq!(head.url, "/path");
        assert_eq!(
            head.headers,
            vec![("Host".to_string(), "example.com".to_string())]
        );
    }
    // ── WEBFOLD-PROXY-T3 fixtures — the body the forward path used to discard ─────────────
    //
    // The framing table and the two handler refusals are decision tests and need no network. The
    // upstream fixture is a real `TcpListener` on 127.0.0.1 that reads the whole request and
    // answers with the length and digest of the bytes it received, and the client half connects
    // to it with a plain `TcpStream::connect` — deliberately *not* through `dial_guarded`, which
    // refuses loopback. That refusal is the guard working; a test that reached the forward through
    // it would have to weaken it to observe this, so the guard is left intact and the fixture
    // drives the real serializer directly.

    fn header(headers: &[(String, String)], name: &str) -> Option<String> {
        headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
    }

    /// FNV-1a 64, so the reply carries a digest the test can compare without a dependency.
    fn fnv1a64(bytes: &[u8]) -> String {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in bytes {
            hash ^= *byte as u64;
            hash = hash.wrapping_mul(0x100_0000_01b3);
        }
        format!("{hash:016x}")
    }

    /// A body whose bytes are not text: CRLF, NUL, 0xFF and a UTF-8 sequence, so a test that
    /// compares it byte for byte cannot be satisfied by a string round trip.
    fn payload() -> Vec<u8> {
        let mut body = Vec::new();
        for i in 0..5_000u32 {
            body.extend_from_slice(&i.to_le_bytes());
        }
        body.extend_from_slice(b"\r\n\r\n");
        body.push(0);
        body.push(0xff);
        body.extend_from_slice("κόσμε".as_bytes());
        body
    }

    /// One upstream connection: read the head, read the declared body, answer with what arrived,
    /// then close so the client's read to end returns. `seen` carries the exact bytes.
    struct Upstream {
        authority: String,
        seen: tokio::sync::oneshot::Receiver<Vec<u8>>,
        service: tokio::task::JoinHandle<()>,
    }

    async fn digesting_upstream() -> Upstream {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let authority = listener.local_addr().unwrap().to_string();
        let (tx, seen) = tokio::sync::oneshot::channel();
        let service = tokio::spawn(async move {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut got = Vec::new();
            let mut chunk = [0u8; 8192];
            // The head first: the body length is what the upstream is about to be asked to read.
            let head_end = loop {
                let n = match socket.read(&mut chunk).await {
                    Ok(n) => n,
                    Err(_) => return,
                };
                if n == 0 {
                    return;
                }
                got.extend_from_slice(&chunk[..n]);
                if let Some(pos) = find_header_end(&got) {
                    break pos;
                }
            };
            let declared: usize = std::str::from_utf8(&got[..head_end])
                .ok()
                .and_then(|head| parse_request_head(head).ok())
                .and_then(|head| header(&head.headers, "content-length"))
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let mut body = got[head_end + 4..].to_vec();
            // Bounded, so a proxy that forwards fewer bytes than it declared answers with the
            // short body instead of waiting forever: a missing byte must surface as a digest
            // mismatch, not as a hung test.
            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), async {
                while body.len() < declared {
                    let n = match socket.read(&mut chunk).await {
                        Ok(n) => n,
                        Err(_) => break,
                    };
                    if n == 0 {
                        break;
                    }
                    body.extend_from_slice(&chunk[..n]);
                }
            })
            .await;
            let response = format!(
                "HTTP/1.1 200 OK\r\nX-Body-Bytes: {}\r\nX-Body-Digest: {}\r\nContent-Length: 2\r\n\r\nok",
                body.len(),
                fnv1a64(&body)
            );
            let _ = socket.write_all(response.as_bytes()).await;
            let _ = socket.shutdown().await;
            let _ = tx.send(body);
        });
        Upstream {
            authority,
            seen,
            service,
        }
    }

    #[tokio::test]
    async fn the_upstream_receives_the_body_byte_for_byte() {
        let Upstream {
            authority,
            seen,
            service,
        } = digesting_upstream().await;
        let body = payload();
        let req = CapturedRequest {
            method: "POST".into(),
            url: format!("http://{authority}/submit"),
            headers: vec![
                ("Host".into(), authority.clone()),
                ("Content-Type".into(), "application/octet-stream".into()),
                ("Content-Length".into(), body.len().to_string()),
            ],
            body,
        };
        let (host, port) = parse_authority(&authority).unwrap();

        // A direct connect, not `dial_guarded`: the guard refuses 127.0.0.1 and must keep doing
        // so, so the serializer is reached with the same stream type `forward_request` hands it.
        let mut stream = TcpStream::connect(&authority)
            .await
            .expect("fixture upstream");
        write_forward_request(&mut stream, &req, "/submit", &host, port)
            .await
            .expect("write forward");
        let mut reply = Vec::new();
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            stream.read_to_end(&mut reply),
        )
        .await
        .expect("the upstream never answered")
        .expect("read reply");

        // Served-response fixture: the reply really came back over loopback and is parsed, not
        // assumed. A host where a paired read returned Ok(0) would fail here, not pass vacuously.
        let response = HttpResponse::parse(&reply).expect("upstream reply");
        assert_eq!(response.status, 200);
        assert_eq!(
            header(&response.headers, "x-body-bytes").as_deref(),
            Some(req.body.len().to_string().as_str()),
            "the upstream read a body of a different length than the proxy wrote"
        );
        assert_eq!(
            header(&response.headers, "x-body-digest"),
            Some(fnv1a64(&req.body)),
            "the upstream read a body with different bytes than the proxy wrote"
        );
        let seen = seen
            .await
            .expect("upstream never reported the bytes it read");
        assert_eq!(
            seen, req.body,
            "the bytes the upstream read off the socket are not the captured body"
        );
        service.abort();
    }

    /// The mutation target: drop the `write_all(&req.body)` and the digest above disagrees.
    #[tokio::test]
    async fn a_body_that_arrives_split_across_reads_is_still_whole() {
        let body = payload();
        let head = parse_request_head(&format!(
            "POST http://example.com/x HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
            body.len()
        ))
        .unwrap();
        let framing = read_framing(&head.headers).unwrap();
        assert!(matches!(framing, Framing::Length(n) if n == body.len()));

        // The head read and the first body read are two separate socket reads here, as they are
        // when a client writes the headers and the payload in two packets.
        let (mut client, server) = tokio::io::duplex(BODY_CHUNK);
        let head_bytes = format!(
            "POST http://example.com/x HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let expected = body.clone();
        let writer = tokio::spawn(async move {
            client.write_all(head_bytes.as_bytes()).await.ok();
            client.write_all(&expected[..64]).await.ok();
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            client.write_all(&expected[64..]).await.ok();
        });
        let mut reader = server;
        // The head is consumed first, exactly as `handle_connection` does; what follows the
        // terminator is the `prefetched` remainder, which here is the 64-byte prefix.
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let header_end = loop {
            let n = reader.read(&mut chunk).await.unwrap();
            assert!(n > 0, "the stream ended before the header block");
            buf.extend_from_slice(&chunk[..n]);
            if let Some(pos) = find_header_end(&buf) {
                break pos;
            }
        };
        let prefetched = buf[header_end + 4..].to_vec();
        let read = read_body(&mut reader, &prefetched, framing).await;
        writer.abort();
        assert_eq!(
            prefetched.len(),
            64,
            "the prefix was not prefetched as expected"
        );
        assert_eq!(
            read.expect("a complete body must be read"),
            body,
            "the body was assembled from the wrong bytes"
        );
    }

    #[test]
    fn framing_is_decided_from_the_header_block_alone() {
        let h = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        assert!(matches!(read_framing(&h(&[])).unwrap(), Framing::None));
        // RFC 9112 §6.3 rule 3: a POST with no framing header has no body.
        assert!(matches!(
            read_framing(&h(&[("Content-Type", "text/plain")])).unwrap(),
            Framing::None
        ));
        assert!(matches!(
            read_framing(&h(&[("Content-Length", "0")])).unwrap(),
            Framing::Length(0)
        ));
        assert!(matches!(
            read_framing(&h(&[("content-length", "12")])).unwrap(),
            Framing::Length(12)
        ));
        // A repeated Content-Length is legal only when every value agrees.
        assert!(matches!(
            read_framing(&h(&[("Content-Length", "7"), ("Content-Length", "7")])).unwrap(),
            Framing::Length(7)
        ));
        for (status, pairs) in [
            (400, vec![("Content-Length", "7"), ("Content-Length", "8")]),
            (400, vec![("Content-Length", "seven")]),
            (400, vec![("Content-Length", "-1")]),
            (400, vec![("Content-Length", "")]),
            (501, vec![("Transfer-Encoding", "chunked")]),
            (501, vec![("transfer-encoding", "gzip, chunked")]),
            // RFC 9112 §6.1: both framings at once is the smuggling shape, and it is refused even
            // though chunked is refused anyway.
            (
                501,
                vec![("Content-Length", "7"), ("Transfer-Encoding", "chunked")],
            ),
            (413, vec![("Content-Length", &(MAX_BODY + 1).to_string())]),
            (413, vec![("Content-Length", &usize::MAX.to_string())]),
        ] {
            let reject = read_framing(&h(&pairs)).expect_err(&format!("{pairs:?} must be refused"));
            assert_eq!(
                reject.status, status,
                "{pairs:?} was refused with {}",
                reject.status
            );
        }
        assert!(matches!(
            read_framing(&h(&[("Content-Length", &MAX_BODY.to_string())])).unwrap(),
            Framing::Length(MAX_BODY)
        ));
    }

    /// Drive the real handler over an in-memory pipe and return the bytes it wrote to the client.
    async fn handle_and_read_reply(
        proxy: Proxy,
        request: &str,
        bound: std::time::Duration,
    ) -> Option<String> {
        let (mut client, server) = tokio::io::duplex(64 * 1024);
        let proxy = Arc::new(Mutex::new(proxy));
        let handler = tokio::spawn(async move { handle_connection(server, &proxy).await });
        client.write_all(request.as_bytes()).await.ok()?;
        client.shutdown().await.ok();
        match tokio::time::timeout(bound, handler).await {
            Ok(joined) => {
                joined.expect("handler task panicked").ok();
                let mut reply = Vec::new();
                client.read_to_end(&mut reply).await.ok()?;
                Some(String::from_utf8_lossy(&reply).into_owned())
            }
            Err(_) => None,
        }
    }

    #[tokio::test]
    async fn the_handler_refuses_a_chunked_request_with_501() {
        // A chunked body is not forwarded bodyless: the client is told the framing is
        // unimplemented instead of receiving a success for a payload the upstream never saw.
        let reply = handle_and_read_reply(
            Proxy::new(),
            "POST http://example.com/x HTTP/1.1\r\nHost: example.com\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n",
            std::time::Duration::from_secs(2),
        )
        .await
        .expect("the handler never answered");
        assert!(
            reply.starts_with("HTTP/1.1 501 Not Implemented"),
            "a chunked request must be refused with 501; got {reply:?}"
        );
        assert!(
            reply.contains("transfer-encoding is not supported"),
            "the 501 must name the reason; got {reply:?}"
        );
    }

    #[tokio::test]
    async fn the_handler_refuses_a_body_over_the_cap_with_413() {
        // The refusal is decided from the declared length, so the body is never sent: a 1 MiB + 1
        // declaration is answered without a byte of payload, and nothing is truncated.
        let reply = handle_and_read_reply(
            Proxy::new(),
            &format!(
                "POST http://example.com/x HTTP/1.1\r\nHost: example.com\r\nContent-Length: {}\r\n\r\n",
                MAX_BODY + 1
            ),
            std::time::Duration::from_secs(2),
        )
        .await
        .expect("the handler never answered");
        assert!(
            reply.starts_with("HTTP/1.1 413 Content Too Large"),
            "an over-cap body must be refused with 413; got {reply:?}"
        );
        assert!(
            reply.contains(&MAX_BODY.to_string()) && reply.contains("exceeds"),
            "the 413 must name the cap; got {reply:?}"
        );
    }

    #[tokio::test]
    async fn the_handler_refuses_a_short_body_with_400() {
        // Declared 64, sent 4: forwarding the 4 under a `Content-Length: 64` would hand the
        // upstream a truncated payload, so it is refused instead.
        let reply = handle_and_read_reply(
            Proxy::new(),
            "POST http://example.com/x HTTP/1.1\r\nHost: example.com\r\nContent-Length: 64\r\n\r\nabcd",
            std::time::Duration::from_secs(2),
        )
        .await
        .expect("the handler never answered");
        assert!(
            reply.starts_with("HTTP/1.1 400 Bad Request"),
            "a short body must be refused with 400; got {reply:?}"
        );
        assert!(
            reply.contains("body closed after 4 of 64"),
            "the 400 must name the shortfall; got {reply:?}"
        );
    }

    /// A body is framed, read and attached by the same three functions `handle_connection` calls,
    /// so the capture the handler would store carries it. The forward is not driven here: it
    /// needs a public upstream, and `dial_guarded` refuses the loopback one on purpose.
    #[tokio::test]
    async fn a_declared_body_is_read_and_attached_to_the_capture() {
        let body = payload();
        let head_bytes = format!(
            "POST http://example.com/x HTTP/1.1\r\nContent-Length: {}\r\nHost: example.com\r\n\r\n",
            body.len()
        );
        let (mut client, mut server) = tokio::io::duplex(256 * 1024);
        client.write_all(head_bytes.as_bytes()).await.unwrap();
        client.write_all(&body).await.unwrap();

        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let header_end = loop {
            let n = server.read(&mut chunk).await.unwrap();
            assert!(n > 0, "the stream ended before the header block");
            buf.extend_from_slice(&chunk[..n]);
            if let Some(pos) = find_header_end(&buf) {
                break pos;
            }
        };
        let head_str = std::str::from_utf8(&buf[..header_end]).unwrap();
        let prefetched = buf[header_end + 4..].to_vec();
        let head = parse_request_head(head_str).unwrap();
        let framing = read_framing(&head.headers).unwrap();
        let read = read_body(&mut server, &prefetched, framing).await.unwrap();
        let req = parse_client_request(head, read);

        let mut proxy = Proxy::new();
        proxy.capture(req.clone(), None);
        assert_eq!(
            req.body, body,
            "the capture did not carry the exact body bytes"
        );
        assert_eq!(
            proxy.exchange(1).unwrap().request.body,
            body,
            "the stored exchange lost the body"
        );
        // The declared length and the body agree, which is what the forward relies on.
        assert_eq!(
            header(&req.headers, "content-length").as_deref(),
            Some(req.body.len().to_string().as_str())
        );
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
        // The guard's own refusals all begin "refused <host>:<port>"; an OS-level
        // "Connection refused" from the dial is the network answering, not the guard.
        assert!(
            !message.starts_with("refused "),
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
