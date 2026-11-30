//! A small, bounded HTTP/1.1 server for the two reference daemons (`computer-audit-receiver` and
//! `computer-audit-signer`'s optional HTTP listener).
//!
//! Deliberately not a web framework: `Connection: close`, `Content-Length` bodies only (no
//! chunked uploads), a header size cap, a body cap, per-connection read and write timeouts, a
//! cap on concurrent connections, optional TLS (rustls, server certificate only). It exists so
//! the reference receiver and signer have no dependency beyond what the library already has, and
//! so tests exercise the real wire format with the real client.

use crate::error::AuditError;
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const MAX_HEAD: usize = 16 * 1024;

/// A parsed request.
#[derive(Clone, Debug)]
pub struct ServerRequest {
    /// `GET`, `POST`, ...
    pub method: String,
    /// Path and query, exactly as sent.
    pub path: String,
    /// Headers, names as sent.
    pub headers: Vec<(String, String)>,
    /// The body (empty when there is none).
    pub body: Vec<u8>,
    /// The peer.
    pub peer: SocketAddr,
}

impl ServerRequest {
    /// The first header called `name`, case-insensitively.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// A response to send.
#[derive(Clone, Debug)]
pub struct ServerResponse {
    /// Status code.
    pub status: u16,
    /// `Content-Type`.
    pub content_type: &'static str,
    /// Body.
    pub body: Vec<u8>,
}

impl ServerResponse {
    /// A JSON response.
    pub fn json(status: u16, value: &serde_json::Value) -> Self {
        Self {
            status,
            content_type: "application/json",
            body: serde_json::to_vec(value).unwrap_or_default(),
        }
    }

    /// A plain-text response.
    pub fn text(status: u16, text: &str) -> Self {
        Self {
            status,
            content_type: "text/plain; charset=utf-8",
            body: text.as_bytes().to_vec(),
        }
    }
}

/// What answers requests.
pub trait RequestHandler: Send + Sync + 'static {
    /// Handles one request.
    fn handle(&self, req: &ServerRequest) -> ServerResponse;
}

impl<F> RequestHandler for F
where
    F: Fn(&ServerRequest) -> ServerResponse + Send + Sync + 'static,
{
    fn handle(&self, req: &ServerRequest) -> ServerResponse {
        self(req)
    }
}

/// Limits of a server.
#[derive(Clone, Copy, Debug)]
pub struct ServerLimits {
    /// Largest request body accepted (`413` above it).
    pub max_body: usize,
    /// Concurrent connections served; further ones wait in the accept queue.
    pub max_connections: usize,
    /// Read and write timeout of one connection.
    pub io_timeout: Duration,
    /// Deadline for receiving one whole request.
    pub request_timeout: Duration,
}

impl Default for ServerLimits {
    fn default() -> Self {
        Self {
            max_body: 1024 * 1024,
            max_connections: 64,
            io_timeout: Duration::from_secs(5),
            request_timeout: Duration::from_secs(15),
        }
    }
}

/// A running server. Dropping it stops it.
pub struct HttpServer {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        422 => "Unprocessable Entity",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

fn read_request<S: Read>(
    s: &mut S,
    peer: SocketAddr,
    limits: &ServerLimits,
) -> Result<ServerRequest, u16> {
    let deadline = Instant::now() + limits.request_timeout;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if buf.len() > MAX_HEAD || Instant::now() > deadline {
            return Err(400);
        }
        match s.read(&mut chunk) {
            Ok(0) | Err(_) => return Err(400),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };
    let head = std::str::from_utf8(&buf[..head_end]).map_err(|_| 400u16)?;
    let mut lines = head.split("\r\n");
    let mut first = lines.next().ok_or(400u16)?.split(' ');
    let (Some(method), Some(path), Some(version)) = (first.next(), first.next(), first.next())
    else {
        return Err(400);
    };
    if !version.starts_with("HTTP/1.") || first.next().is_some() {
        return Err(400);
    }
    let mut headers = Vec::new();
    for l in lines {
        let (n, v) = l.split_once(':').ok_or(400u16)?;
        headers.push((n.trim().to_string(), v.trim().to_string()));
    }
    if headers
        .iter()
        .any(|(n, _)| n.eq_ignore_ascii_case("transfer-encoding"))
    {
        return Err(400);
    }
    let mut lengths = headers
        .iter()
        .filter(|(n, _)| n.eq_ignore_ascii_case("content-length"));
    let len: usize = match (lengths.next(), lengths.next()) {
        (None, _) => 0,
        (Some((_, v)), None) => v.parse().map_err(|_| 400u16)?,
        _ => return Err(400),
    };
    if len > limits.max_body {
        return Err(413);
    }
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        if Instant::now() > deadline {
            return Err(400);
        }
        match s.read(&mut chunk) {
            Ok(0) | Err(_) => return Err(400),
            Ok(n) => body.extend_from_slice(&chunk[..n]),
        }
    }
    body.truncate(len);
    Ok(ServerRequest {
        method: method.to_string(),
        path: path.to_string(),
        headers,
        body,
        peer,
    })
}

fn write_response<S: Write>(s: &mut S, r: &ServerResponse) {
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\r\n",
        r.status,
        reason(r.status),
        r.content_type,
        r.body.len()
    );
    let _ = s
        .write_all(head.as_bytes())
        .and_then(|()| s.write_all(&r.body))
        .and_then(|()| s.flush());
}

fn serve_one<S: Read + Write>(
    mut s: S,
    peer: SocketAddr,
    handler: &dyn RequestHandler,
    limits: &ServerLimits,
) {
    let resp = match read_request(&mut s, peer, limits) {
        Ok(req) => handler.handle(&req),
        Err(code) => ServerResponse::json(code, &serde_json::json!({ "error": "bad_request" })),
    };
    write_response(&mut s, &resp);
}

impl HttpServer {
    /// Serves plain HTTP on `addr` (use port 0 for an ephemeral one).
    pub fn bind(
        addr: SocketAddr,
        limits: ServerLimits,
        handler: Arc<dyn RequestHandler>,
    ) -> Result<Self, AuditError> {
        Self::start(addr, limits, handler, None)
    }

    /// Serves HTTPS on `addr` with the given server configuration.
    pub fn bind_tls(
        addr: SocketAddr,
        limits: ServerLimits,
        handler: Arc<dyn RequestHandler>,
        tls: Arc<ServerConfig>,
    ) -> Result<Self, AuditError> {
        Self::start(addr, limits, handler, Some(tls))
    }

    fn start(
        addr: SocketAddr,
        limits: ServerLimits,
        handler: Arc<dyn RequestHandler>,
        tls: Option<Arc<ServerConfig>>,
    ) -> Result<Self, AuditError> {
        let listener = TcpListener::bind(addr).map_err(|e| AuditError::io(addr.to_string(), e))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| AuditError::io(addr.to_string(), e))?;
        let local = listener
            .local_addr()
            .map_err(|e| AuditError::io(addr.to_string(), e))?;
        let stop = Arc::new(AtomicBool::new(false));
        let sp = stop.clone();
        let live = Arc::new(AtomicUsize::new(0));
        let handle = std::thread::spawn(move || {
            while !sp.load(Ordering::Relaxed) {
                if live.load(Ordering::Relaxed) >= limits.max_connections {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                match listener.accept() {
                    Ok((tcp, peer)) => {
                        let _ = tcp.set_nonblocking(false);
                        let _ = tcp.set_read_timeout(Some(limits.io_timeout));
                        let _ = tcp.set_write_timeout(Some(limits.io_timeout));
                        let (h, tls, live) = (handler.clone(), tls.clone(), live.clone());
                        live.fetch_add(1, Ordering::Relaxed);
                        std::thread::spawn(move || {
                            serve_conn(tcp, peer, h.as_ref(), &limits, tls);
                            live.fetch_sub(1, Ordering::Relaxed);
                        });
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Ok(Self {
            addr: local,
            stop,
            handle: Some(handle),
        })
    }

    /// The address actually bound.
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// Stops accepting and waits for the accept loop.
    pub fn shutdown(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn serve_conn(
    tcp: TcpStream,
    peer: SocketAddr,
    handler: &dyn RequestHandler,
    limits: &ServerLimits,
    tls: Option<Arc<ServerConfig>>,
) {
    match tls {
        None => serve_one(tcp, peer, handler, limits),
        Some(cfg) => {
            let Ok(conn) = ServerConnection::new(cfg) else {
                return;
            };
            let mut s = StreamOwned::new(conn, tcp);
            while s.conn.is_handshaking() {
                if s.conn.complete_io(&mut s.sock).is_err() {
                    return;
                }
            }
            let resp = match read_request(&mut s, peer, limits) {
                Ok(req) => handler.handle(&req),
                Err(code) => {
                    ServerResponse::json(code, &serde_json::json!({ "error": "bad_request" }))
                }
            };
            write_response(&mut s, &resp);
            s.conn.send_close_notify();
            let _ = s.conn.complete_io(&mut s.sock);
        }
    }
}

impl Drop for HttpServer {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

/// A rustls server configuration from PEM files: the certificate chain and the private key.
pub fn tls_server_config(
    cert_chain_pem: &std::path::Path,
    key_pem: &std::path::Path,
) -> Result<Arc<ServerConfig>, AuditError> {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(cert_chain_pem)
        .map_err(|e| AuditError::Key(format!("{}: {e}", cert_chain_pem.display())))?
        .collect::<Result<_, _>>()
        .map_err(|e| AuditError::Key(format!("{}: {e}", cert_chain_pem.display())))?;
    let key = PrivateKeyDer::from_pem_file(key_pem)
        .map_err(|e| AuditError::Key(format!("{}: {e}", key_pem.display())))?;
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| AuditError::Key(format!("TLS: {e}")))?
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map_err(|e| AuditError::Key(format!("TLS certificate: {e}")))?;
    Ok(Arc::new(cfg))
}
