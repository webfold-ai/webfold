//! Provider-neutral HTTP shipping: a webhook-style audit sink and an anchor client.
//!
//! No vendor SDK. [`HttpTransport`] is the seam: [`PlainHttp`] is a small, bounded HTTP/1.1 client
//! over `std::net` for `http://` URLs (a loopback or mesh address); [`crate::TlsHttp`] is the same
//! client over rustls for `https://` URLs (private CA bundle, system roots, optional SPKI pin);
//! [`crate::AutoHttp`] picks by scheme. A URL that says `https://` is refused by [`PlainHttp`]
//! rather than quietly downgraded, and `http://` is refused by [`crate::TlsHttp`].
//!
//! **In the platform**, outbound HTTP from a Rust service is supposed to go through `safe-fetch`
//! (`hosting-runtime`). That crate is async (`reqwest`) and refuses private and loopback
//! destinations unless an allow-list names them, so it is not linked here: the sinks only need an
//! [`HttpTransport`], and a `SafeFetchTransport` adapter in `hosting-runtime` (blocking on
//! `safe_fetch` with `max_redirects: Some(0)`, an `allowlist_env_key` naming the audit receiver,
//! and the request's headers and body) replaces [`crate::AutoHttp`] without touching a sink. See
//! `docs/desktop/computers/audit.md` for what each transport does and does not guarantee.
//!
//! **Audit batches** are `POST`ed as canonical JSON (object keys sorted, no whitespace: the form the
//! platform's `audit-chain` hashes) and signed with the Standard Webhooks / Svix wire contract that
//! `hosting-runtime`'s `svix-wire` crate implements (`webhook-id`, `webhook-timestamp`,
//! `webhook-signature: v1,<base64 HMAC-SHA256 of "{id}.{timestamp}.{body}">`):
//!
//! ```text
//! POST <url>        {"computer":"<id>","events":[...],"first_seq":N,"tenant":"<t>"}
//! 2xx               stored (re-sending the identical batch must also answer 2xx: idempotent on id)
//! 409               the receiver holds *different* events for these sequence numbers: not retried
//! 408/425/429/5xx   retry later; other 4xx: refused, not retried
//! ```
//!
//! **Anchors** are `POST`ed as the signed note itself (`text/plain`), `Idempotency-Key:
//! <computer>/<seq>`; the receiver should verify the signature, store append-only, and answer
//! `409` for a different note with the same sequence number.

use crate::anchor::{check_publish, parse_anchor_file, AnchorSink, PublishAction, SignedAnchor};
use crate::error::AuditError;
use crate::sink::{check_continuation, AuditSink, Tail};
use crate::util::{b64_decode, b64_encode, SystemWallClock, WallClock};
use computer_takeover::{genesis, Event};
use hmac::{Hmac, Mac};
use serde_json::Value;
use sha2::Sha256;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

/// A request to send.
#[derive(Clone, Debug)]
pub struct HttpRequest<'a> {
    /// `GET` or `POST`.
    pub method: &'a str,
    /// The full URL.
    pub url: &'a str,
    /// Extra headers (validated: no CR, LF or control characters).
    pub headers: &'a [(String, String)],
    /// The body (empty for `GET`).
    pub body: &'a [u8],
}

/// A response.
#[derive(Clone, Debug)]
pub struct HttpResponse {
    /// Status code.
    pub status: u16,
    /// Body, at most the transport's limit.
    pub body: Vec<u8>,
}

/// Sends one HTTP request and returns the response.
pub trait HttpTransport: Send + Sync {
    /// Performs the exchange. A non-2xx status is a response, not an error.
    fn send(&self, req: &HttpRequest<'_>) -> Result<HttpResponse, AuditError>;
}

fn net(why: impl Into<String>) -> AuditError {
    AuditError::Http {
        why: why.into(),
        retryable: true,
    }
}

fn refused(why: impl Into<String>) -> AuditError {
    AuditError::Http {
        why: why.into(),
        retryable: false,
    }
}

/// A bounded HTTP/1.1 client over `std::net` for `http://` URLs.
#[derive(Clone, Debug)]
pub struct PlainHttp {
    /// Connect timeout.
    pub connect_timeout: Duration,
    /// Timeout of each read or write.
    pub io_timeout: Duration,
    /// Deadline for the whole exchange.
    pub total_timeout: Duration,
    /// Largest response body accepted.
    pub max_response: usize,
}

impl Default for PlainHttp {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(3),
            io_timeout: Duration::from_secs(5),
            total_timeout: Duration::from_secs(15),
            max_response: 1024 * 1024,
        }
    }
}

const MAX_HEAD: usize = 16 * 1024;

/// A parsed `http://` or `https://` URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ParsedUrl {
    pub https: bool,
    pub host: String,
    pub port: u16,
    pub path: String,
}

/// Query parameter names that must not carry a secret (`safe-fetch` refuses the same).
const SENSITIVE_QUERY: &[&str] = &[
    "token",
    "access_token",
    "api_key",
    "apikey",
    "key",
    "secret",
    "password",
    "passwd",
    "auth",
    "signature",
    "sig",
];

/// Parses a URL strictly: no whitespace or control characters, no credentials, no secret-looking
/// query parameters, a plain host (DNS name, IPv4 or bracketed IPv6).
pub(crate) fn parse_url(url: &str) -> Result<ParsedUrl, AuditError> {
    if url.bytes().any(|b| b <= b' ' || b >= 0x7f) {
        return Err(refused("URL contains whitespace or control characters"));
    }
    let (https, rest) = if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else {
        return Err(refused("URL must start with http:// or https://"));
    };
    let (authority, path) = match rest.find(['/', '?']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let path = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    if let Some((_, q)) = path.split_once('?') {
        let q = q.split('#').next().unwrap_or("");
        for pair in q.split('&') {
            let name = pair.split('=').next().unwrap_or("").to_ascii_lowercase();
            if SENSITIVE_QUERY.contains(&name.as_str()) {
                return Err(refused(
                    "the URL's query string carries a secret-looking parameter; use the bearer option",
                ));
            }
        }
    }
    if authority.contains('@') {
        return Err(refused(
            "credentials in URLs are not accepted; use the bearer option",
        ));
    }
    let default_port = if https { 443 } else { 80 };
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let (h, after) = v6
            .split_once(']')
            .ok_or_else(|| refused("bad IPv6 literal"))?;
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse().map_err(|_| refused("bad port"))?,
            None if after.is_empty() => default_port,
            None => return Err(refused("bad authority")),
        };
        (h.to_string(), port)
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse().map_err(|_| refused("bad port"))?),
            None => (authority.to_string(), default_port),
        }
    };
    if host.is_empty()
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'))
    {
        return Err(refused("bad host"));
    }
    Ok(ParsedUrl {
        https,
        host,
        port,
        path,
    })
}

/// `(host, port, path-and-query)` of an `http://` URL.
pub(crate) fn parse_http_url(url: &str) -> Result<(String, u16, String), AuditError> {
    let u = parse_url(url)?;
    if u.https {
        return Err(refused(
            "https is not supported by PlainHttp: use TlsHttp (or AutoHttp), terminate TLS in a local sidecar, or supply an HttpTransport",
        ));
    }
    Ok((u.host, u.port, u.path))
}

pub(crate) fn check_header(name: &str, value: &str) -> Result<(), AuditError> {
    let name_ok = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    let value_ok = !value.bytes().any(|b| b < b' ' && b != b'\t' || b == 0x7f);
    if name_ok && value_ok {
        Ok(())
    } else {
        Err(refused("invalid header"))
    }
}

impl PlainHttp {
    /// Opens a TCP connection with the configured timeouts (shared with the TLS transport).
    pub(crate) fn connect(&self, host: &str, port: u16) -> Result<TcpStream, AuditError> {
        let addrs: Vec<_> = (host, port)
            .to_socket_addrs()
            .map_err(|e| net(format!("resolving {host}: {e}")))?
            .collect();
        let mut last = net("no address");
        let mut stream = None;
        for a in addrs {
            match TcpStream::connect_timeout(&a, self.connect_timeout) {
                Ok(s) => {
                    stream = Some(s);
                    break;
                }
                Err(e) => last = net(format!("connecting to {a}: {e}")),
            }
        }
        let s = stream.ok_or(last)?;
        s.set_read_timeout(Some(self.io_timeout))
            .map_err(|e| net(e.to_string()))?;
        s.set_write_timeout(Some(self.io_timeout))
            .map_err(|e| net(e.to_string()))?;
        let _ = s.set_nodelay(true);
        Ok(s)
    }

    /// Writes the request and reads the response over any byte stream.
    pub(crate) fn exchange<S: Read + Write>(
        &self,
        s: &mut S,
        host: &str,
        port: u16,
        path: &str,
        req: &HttpRequest<'_>,
        deadline: Instant,
    ) -> Result<HttpResponse, AuditError> {
        let mut head = format!(
            "{} {path} HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\nUser-Agent: computer-audit/1\r\nContent-Length: {}\r\n",
            req.method,
            req.body.len()
        );
        for (n, v) in req.headers {
            check_header(n, v)?;
            head.push_str(&format!("{n}: {v}\r\n"));
        }
        head.push_str("\r\n");
        s.write_all(head.as_bytes())
            .and_then(|()| s.write_all(req.body))
            .and_then(|()| s.flush())
            .map_err(|e| net(format!("sending: {e}")))?;
        self.read_response(s, deadline)
    }
}

impl HttpTransport for PlainHttp {
    fn send(&self, req: &HttpRequest<'_>) -> Result<HttpResponse, AuditError> {
        if !matches!(req.method, "GET" | "POST") {
            return Err(refused("unsupported method"));
        }
        let (host, port, path) = parse_http_url(req.url)?;
        let deadline = Instant::now() + self.total_timeout;
        let mut s = self.connect(&host, port)?;
        self.exchange(&mut s, &host, port, &path, req, deadline)
    }
}

impl PlainHttp {
    fn read_response<S: Read>(
        &self,
        s: &mut S,
        deadline: Instant,
    ) -> Result<HttpResponse, AuditError> {
        let mut buf: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 8192];
        let mut eof = false;
        let head_end = loop {
            if let Some(i) = find(&buf, b"\r\n\r\n") {
                break i;
            }
            if buf.len() > MAX_HEAD {
                return Err(net("response head too large"));
            }
            if Instant::now() > deadline {
                return Err(net("timed out"));
            }
            match s.read(&mut chunk) {
                Ok(0) => return Err(net("connection closed before the response head")),
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
                Err(e) => return Err(net(format!("reading: {e}"))),
            }
        };
        let head =
            std::str::from_utf8(&buf[..head_end]).map_err(|_| net("response head is not UTF-8"))?;
        let mut lines = head.split("\r\n");
        let status_line = lines.next().unwrap_or("");
        let mut parts = status_line.split(' ');
        let (Some(version), Some(code)) = (parts.next(), parts.next()) else {
            return Err(net("malformed status line"));
        };
        if !version.starts_with("HTTP/1.") {
            return Err(net("not an HTTP/1.x response"));
        }
        let status: u16 = code.parse().map_err(|_| net("malformed status code"))?;
        let mut content_length: Option<usize> = None;
        let mut chunked = false;
        for l in lines {
            let Some((n, v)) = l.split_once(':') else {
                return Err(net("malformed header"));
            };
            let (n, v) = (n.trim().to_ascii_lowercase(), v.trim());
            if n == "content-length" {
                content_length = Some(v.parse().map_err(|_| net("bad content-length"))?);
            } else if n == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked") {
                chunked = true;
            }
        }
        let mut body_raw = buf[head_end + 4..].to_vec();
        let limit = self.max_response;
        let mut read_more = |body: &mut Vec<u8>, eof: &mut bool| -> Result<(), AuditError> {
            if Instant::now() > deadline {
                return Err(net("timed out"));
            }
            match s.read(&mut chunk) {
                Ok(0) => *eof = true,
                Ok(n) => body.extend_from_slice(&chunk[..n]),
                Err(e) => return Err(net(format!("reading: {e}"))),
            }
            Ok(())
        };
        let body = if chunked {
            loop {
                match decode_chunked(&body_raw, limit)? {
                    Some(b) => break b,
                    None => {
                        if eof {
                            return Err(net("truncated chunked body"));
                        }
                        read_more(&mut body_raw, &mut eof)?;
                    }
                }
            }
        } else if let Some(n) = content_length {
            if n > limit {
                return Err(refused("response body too large"));
            }
            while body_raw.len() < n {
                if eof {
                    return Err(net("truncated body"));
                }
                read_more(&mut body_raw, &mut eof)?;
            }
            body_raw.truncate(n);
            body_raw
        } else {
            while !eof {
                if body_raw.len() > limit {
                    return Err(refused("response body too large"));
                }
                read_more(&mut body_raw, &mut eof)?;
            }
            body_raw
        };
        Ok(HttpResponse { status, body })
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Decodes a complete chunked body, or `None` if more bytes are needed.
fn decode_chunked(raw: &[u8], limit: usize) -> Result<Option<Vec<u8>>, AuditError> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    loop {
        let Some(nl) = find(&raw[pos..], b"\r\n") else {
            return Ok(None);
        };
        let size_text =
            std::str::from_utf8(&raw[pos..pos + nl]).map_err(|_| net("bad chunk size"))?;
        let size_text = size_text.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_text, 16).map_err(|_| net("bad chunk size"))?;
        pos += nl + 2;
        if size == 0 {
            // Trailers (if any) end with a blank line; we only need to know the body is complete.
            return Ok(
                if find(&raw[pos - 2..], b"\r\n\r\n").is_some() || raw[pos..].starts_with(b"\r\n") {
                    Some(out)
                } else {
                    None
                },
            );
        }
        if out.len().saturating_add(size) > limit {
            return Err(refused("response body too large"));
        }
        if raw.len() < pos + size + 2 {
            return Ok(None);
        }
        out.extend_from_slice(&raw[pos..pos + size]);
        if &raw[pos + size..pos + size + 2] != b"\r\n" {
            return Err(net("bad chunk framing"));
        }
        pos += size + 2;
    }
}

/// The webhook signing secret (`whsec_<base64>`, or bare base64), as in `svix-wire`.
#[derive(Clone)]
pub struct WebhookSecret(Vec<u8>);

impl std::fmt::Debug for WebhookSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WebhookSecret(<redacted>)")
    }
}

impl WebhookSecret {
    /// Parses `whsec_<base64>` or bare base64.
    pub fn parse(text: &str) -> Result<Self, AuditError> {
        let b = text.trim().strip_prefix("whsec_").unwrap_or(text.trim());
        let bytes = b64_decode(b).filter(|v| !v.is_empty()).ok_or_else(|| {
            AuditError::Key(
                "webhook secret is not base64 (with or without the whsec_ prefix)".into(),
            )
        })?;
        Ok(Self(bytes))
    }

    /// `v1,<base64 HMAC-SHA256 of "{id}.{timestamp}.{body}">`.
    pub fn sign(&self, id: &str, timestamp: i64, body: &[u8]) -> Result<String, AuditError> {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.0)
            .map_err(|_| AuditError::Key("unusable webhook secret".into()))?;
        mac.update(id.as_bytes());
        mac.update(b".");
        mac.update(timestamp.to_string().as_bytes());
        mac.update(b".");
        mac.update(body);
        Ok(format!("v1,{}", b64_encode(&mac.finalize().into_bytes())))
    }
}

/// Canonical JSON: object keys sorted recursively, no whitespace. The form the platform's
/// `audit-chain` hashes, so the receiver can chain our payload as it is.
pub fn canonical_json(v: &Value) -> String {
    let mut out = String::new();
    write_canonical(&mut out, v);
    out
}

fn write_canonical(out: &mut String, v: &Value) {
    match v {
        Value::Object(map) => {
            out.push('{');
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String((*k).clone()).to_string());
                out.push(':');
                if let Some(x) = map.get(*k) {
                    write_canonical(out, x);
                }
            }
            out.push('}');
        }
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(out, x);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// `url?computer=<id>` (or `&computer=` when the URL already has a query).
fn with_computer(url: &str, computer: &str) -> String {
    let sep = if url.contains('?') { '&' } else { '?' };
    format!("{url}{sep}computer={computer}")
}

/// The receiver's `409` carries `{"error":"gap","expected":N}` when it is merely behind this
/// sender, and anything else (a conflict) when it holds different history.
fn conflict_or_gap(body: &[u8], conflict: impl FnOnce() -> AuditError) -> AuditError {
    #[derive(serde::Deserialize)]
    struct Gap {
        error: String,
        expected: Option<u64>,
    }
    match serde_json::from_slice::<Gap>(body) {
        Ok(Gap {
            error,
            expected: Some(n),
        }) if error == "gap" => AuditError::ReceiverBehind { expected_seq: n },
        _ => conflict(),
    }
}

fn classify(status: u16, what: &str) -> AuditError {
    let retryable = matches!(status, 408 | 425 | 429) || status >= 500;
    AuditError::Http {
        why: format!("{what}: HTTP {status}"),
        retryable,
    }
}

/// Where and how to send.
#[derive(Clone, Debug)]
pub struct HttpSinkConfig {
    /// The endpoint.
    pub url: String,
    /// `Authorization: Bearer <token>`, if the receiver wants one.
    pub bearer: Option<String>,
    /// Sign requests under the Svix wire contract.
    pub secret: Option<WebhookSecret>,
    /// Included in audit batches so the receiver can chain them per tenant.
    pub tenant: Option<String>,
}

fn auth_headers(
    cfg: &HttpSinkConfig,
    id: &str,
    body: &[u8],
    wall: &dyn WallClock,
) -> Result<Vec<(String, String)>, AuditError> {
    let mut h = vec![("Idempotency-Key".to_string(), id.to_string())];
    if let Some(b) = &cfg.bearer {
        h.push(("Authorization".into(), format!("Bearer {b}")));
    }
    if let Some(s) = &cfg.secret {
        let ts = i64::try_from(wall.now_ms() / 1000).unwrap_or(0);
        h.push(("webhook-id".into(), id.to_string()));
        h.push(("webhook-timestamp".into(), ts.to_string()));
        h.push(("webhook-signature".into(), s.sign(id, ts, body)?));
    }
    Ok(h)
}

/// Ships audit batches to an HTTP receiver. Same continuity rules as every [`AuditSink`].
pub struct HttpAuditSink {
    cfg: HttpSinkConfig,
    transport: Box<dyn HttpTransport>,
    wall: Box<dyn WallClock>,
    context: String,
    tail: Tail,
    last: Option<Event>,
}

impl HttpAuditSink {
    /// A sink for Computer `context`, starting from its first event.
    pub fn new(
        context: &str,
        cfg: HttpSinkConfig,
        transport: Box<dyn HttpTransport>,
    ) -> Result<Self, AuditError> {
        crate::sink::validate_context(context)?;
        // Malformed URLs are refused here; whether the scheme can be served is the transport's call.
        parse_url(&cfg.url)?;
        Ok(Self {
            cfg,
            transport,
            wall: Box::new(SystemWallClock),
            context: context.to_string(),
            tail: Tail {
                next_seq: 0,
                head: genesis(context),
            },
            last: None,
        })
    }

    /// Replaces the clock used for webhook timestamps (tests).
    pub fn with_clock(mut self, wall: Box<dyn WallClock>) -> Self {
        self.wall = wall;
        self
    }
}

impl AuditSink for HttpAuditSink {
    fn append(&mut self, events: &[Event]) -> Result<(), AuditError> {
        if events.is_empty() {
            return Ok(());
        }
        check_continuation(&self.context, self.last.as_ref(), &self.tail, events)?;
        let mut body = serde_json::json!({
            "computer": self.context,
            "first_seq": events[0].seq,
            "events": events,
        });
        if let (Some(t), Some(o)) = (&self.cfg.tenant, body.as_object_mut()) {
            o.insert("tenant".into(), Value::String(t.clone()));
        }
        let body = canonical_json(&body).into_bytes();
        let id = format!("{}:{}", self.context, events[0].seq);
        let mut headers = auth_headers(&self.cfg, &id, &body, self.wall.as_ref())?;
        headers.push(("Content-Type".into(), "application/json".into()));
        let r = self.transport.send(&HttpRequest {
            method: "POST",
            url: &self.cfg.url,
            headers: &headers,
            body: &body,
        })?;
        match r.status {
            200..=299 => {
                if let Some(l) = events.last() {
                    self.tail = Tail {
                        next_seq: l.seq.saturating_add(1),
                        head: l.hash,
                    };
                    self.last = Some(l.clone());
                }
                Ok(())
            }
            409 => Err(conflict_or_gap(&r.body, || AuditError::Chain {
                index: 0,
                reason: "the receiver holds different events for these sequence numbers".into(),
            })),
            s => Err(classify(s, "audit batch")),
        }
    }

    fn resume_after(&mut self, last: &Event) -> Result<(), AuditError> {
        self.tail = Tail {
            next_seq: last.seq.saturating_add(1),
            head: last.hash,
        };
        self.last = Some(last.clone());
        Ok(())
    }

    fn rewind(&mut self) {
        self.tail = Tail {
            next_seq: 0,
            head: genesis(&self.context),
        };
        self.last = None;
    }

    fn tail(&self) -> Tail {
        self.tail.clone()
    }

    fn last_event(&self) -> Option<Event> {
        self.last.clone()
    }

    fn read_all(&self) -> Result<Vec<Event>, AuditError> {
        let headers = auth_headers(
            &self.cfg,
            &format!("{}:read", self.context),
            b"",
            self.wall.as_ref(),
        )?;
        let url = with_computer(&self.cfg.url, &self.context);
        let r = self.transport.send(&HttpRequest {
            method: "GET",
            url: &url,
            headers: &headers,
            body: b"",
        })?;
        if !(200..=299).contains(&r.status) {
            return Err(classify(r.status, "reading audit events"));
        }
        #[derive(serde::Deserialize)]
        struct Reply {
            events: Vec<Event>,
        }
        let reply: Reply =
            serde_json::from_slice(&r.body).map_err(|e| refused(format!("bad reply: {e}")))?;
        Ok(reply.events)
    }
}

/// Publishes signed anchors to an HTTP receiver (in production: the platform's audit-chain service).
pub struct HttpAnchorSink {
    cfg: HttpSinkConfig,
    transport: Box<dyn HttpTransport>,
    wall: Box<dyn WallClock>,
    last: Option<SignedAnchor>,
    computer: Option<String>,
}

impl HttpAnchorSink {
    /// An anchor client.
    pub fn new(cfg: HttpSinkConfig, transport: Box<dyn HttpTransport>) -> Self {
        Self {
            cfg,
            transport,
            wall: Box::new(SystemWallClock),
            last: None,
            computer: None,
        }
    }

    /// Names the Computer whose series this client reads back (`read_all`).
    pub fn for_computer(mut self, computer: &str) -> Self {
        self.computer = Some(computer.to_string());
        self
    }

    /// Replaces the clock used for webhook timestamps (tests).
    pub fn with_clock(mut self, wall: Box<dyn WallClock>) -> Self {
        self.wall = wall;
        self
    }
}

impl AnchorSink for HttpAnchorSink {
    fn resume_after(&mut self, last: &SignedAnchor) {
        self.last = Some(last.clone());
    }

    fn rewind(&mut self) {
        self.last = None;
    }

    fn publish(&mut self, anchor: &SignedAnchor) -> Result<(), AuditError> {
        if check_publish(self.last.as_ref(), anchor)? == PublishAction::AlreadyStored {
            return Ok(());
        }
        let id = format!("{}/{}", anchor.anchor.computer, anchor.anchor.seq);
        let mut headers = auth_headers(&self.cfg, &id, anchor.to_bytes(), self.wall.as_ref())?;
        headers.push(("Content-Type".into(), "text/plain; charset=utf-8".into()));
        headers.push(("X-Anchor-Seq".into(), anchor.anchor.seq.to_string()));
        let r = self.transport.send(&HttpRequest {
            method: "POST",
            url: &self.cfg.url,
            headers: &headers,
            body: anchor.to_bytes(),
        })?;
        match r.status {
            200..=299 => {
                self.last = Some(anchor.clone());
                Ok(())
            }
            409 => Err(conflict_or_gap(&r.body, || AuditError::AnchorConflict {
                seq: anchor.anchor.seq,
            })),
            s => Err(classify(s, "anchor")),
        }
    }

    fn read_all(&self) -> Result<Vec<SignedAnchor>, AuditError> {
        let headers = auth_headers(&self.cfg, "anchors:read", b"", self.wall.as_ref())?;
        let url = match &self.computer {
            Some(c) => with_computer(&self.cfg.url, c),
            None => self.cfg.url.clone(),
        };
        let r = self.transport.send(&HttpRequest {
            method: "GET",
            url: &url,
            headers: &headers,
            body: b"",
        })?;
        if !(200..=299).contains(&r.status) {
            return Err(classify(r.status, "reading anchors"));
        }
        Ok(parse_anchor_file(std::path::Path::new(&self.cfg.url), &r.body)?.anchors)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn the_signature_matches_an_independent_hmac_computation() {
        // Reference computed outside this crate:
        //   python3 -c "import hmac,hashlib,base64;k=base64.b64decode('dGVzdC1zZWNyZXQtdmFsdWUtMDEyMzQ1Njc4OQ==');
        //   print(base64.b64encode(hmac.new(k,b'msg_1.1700000000.{\"a\":1}',hashlib.sha256).digest()).decode())"
        // (the same secret and wire contract as hosting-runtime's `svix-wire` tests)
        let s = WebhookSecret::parse("whsec_dGVzdC1zZWNyZXQtdmFsdWUtMDEyMzQ1Njc4OQ==").unwrap();
        assert_eq!(
            s.sign("msg_1", 1_700_000_000, br#"{"a":1}"#).unwrap(),
            "v1,yRdn3UA8AQl2iTr0TyILATeCvVr3969lwvuL4z0EGRQ="
        );
        assert!(WebhookSecret::parse("whsec_!!!").is_err());
        assert!(format!("{s:?}").contains("redacted"));
    }

    #[test]
    fn canonical_json_sorts_keys_recursively() {
        let v: Value =
            serde_json::from_str(r#"{"b":[{"z":1,"a":2}],"a":"x\ny","c":null}"#).unwrap();
        assert_eq!(
            canonical_json(&v),
            r#"{"a":"x\ny","b":[{"a":2,"z":1}],"c":null}"#
        );
    }

    #[test]
    fn urls_are_parsed_strictly() {
        assert_eq!(
            parse_http_url("http://127.0.0.1:8080/a/b?c=d").unwrap(),
            ("127.0.0.1".into(), 8080, "/a/b?c=d".into())
        );
        assert_eq!(
            parse_http_url("http://h.example").unwrap(),
            ("h.example".into(), 80, "/".into())
        );
        assert_eq!(
            parse_http_url("http://[::1]:9/x").unwrap(),
            ("::1".into(), 9, "/x".into())
        );
        for bad in [
            "https://x/",
            "ftp://x/",
            "http://user:pw@x/",
            "http://x y/",
            "http://x/\r\nHost: evil",
            "http://x:99999/",
            "http://",
            "http:///path",
            "http://exa_mple/",
        ] {
            assert!(parse_http_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn header_injection_is_refused() {
        assert!(check_header("X-A", "ok").is_ok());
        assert!(check_header("X-A", "bad\r\nX-B: 1").is_err());
        assert!(check_header("X A", "v").is_err());
        assert!(check_header("", "v").is_err());
    }

    #[test]
    fn chunked_bodies_decode_incrementally() {
        let raw = b"4\r\nWiki\r\n5\r\npedia\r\n0\r\n\r\n";
        for cut in 0..raw.len() {
            assert_eq!(decode_chunked(&raw[..cut], 100).unwrap(), None, "cut={cut}");
        }
        assert_eq!(decode_chunked(raw, 100).unwrap().unwrap(), b"Wikipedia");
        assert!(decode_chunked(raw, 5).is_err(), "limit");
        assert!(decode_chunked(b"zz\r\n", 100).is_err());
    }
}
