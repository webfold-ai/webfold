//! Verified TLS client configuration and a minimal HTTPS GET, shared by the SMTP STARTTLS probe
//! ([`super::smtp`]) and the MTA-STS policy fetch ([`super::mail`]).
//!
//! Certificate trust is never decided here. Every handshake goes through rustls's WebPKI
//! verifier against the system root store, the same decision `ssl_chain` makes. This module
//! only builds the configuration and carries the bytes.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use rustls::{ClientConfig, RootCertStore};
use rustls_pki_types::ServerName;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// Response bodies larger than this are refused. It bounds memory for every caller. MTA-STS
/// policies are a few hundred bytes, the RDAP bootstrap file is about 70 KB, and the logo check
/// applies its own 32 KB limit on top of this one.
const MAX_BODY_BYTES: u64 = 1024 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(10);

static CONFIG: OnceLock<Result<Arc<ClientConfig>, String>> = OnceLock::new();

/// A client configuration that verifies server certificates against the system root store.
/// Built once per process. The error case is a store with no usable roots.
pub fn verified_config() -> Result<Arc<ClientConfig>, String> {
    CONFIG
        .get_or_init(|| {
            // rustls needs one process-wide crypto provider. Installing it again fails, and that
            // failure is harmless because the first install wins.
            let _ = rustls::crypto::ring::default_provider().install_default();
            let mut roots = RootCertStore::empty();
            for cert in rustls_native_certs::load_native_certs().certs {
                let _ = roots.add(cert);
            }
            if roots.is_empty() {
                return Err("no usable root certificates in the system store".to_string());
            }
            Ok(Arc::new(
                ClientConfig::builder()
                    .with_root_certificates(roots)
                    .with_no_client_auth(),
            ))
        })
        .clone()
}

/// The proxy named by `HTTPS_PROXY` (or `https_proxy`), as `(host, port)`. Only `http://host:port`
/// proxies are read, since the proxy is reached in plain text and then asked for a CONNECT tunnel.
pub fn https_proxy_from_env() -> Option<(String, u16)> {
    let raw = std::env::var("HTTPS_PROXY")
        .or_else(|_| std::env::var("https_proxy"))
        .ok()?;
    parse_proxy(&raw)
}

/// Parses `http://host:port` (the scheme and trailing slash are optional). A missing port is 80.
pub fn parse_proxy(raw: &str) -> Option<(String, u16)> {
    let rest = raw.trim().strip_prefix("http://").unwrap_or(raw.trim());
    let rest = rest.trim_end_matches('/');
    if rest.is_empty() {
        return None;
    }
    match rest.rsplit_once(':') {
        Some((host, port)) => Some((host.to_string(), port.parse().ok()?)),
        None => Some((rest.to_string(), 80)),
    }
}

/// Whether a CONNECT reply is a success, from its status line.
pub fn connect_reply_ok(head: &str) -> bool {
    head.lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .is_some_and(|code| code == "200")
}

/// Public probes resolve once with the same Webfold destination policy as
/// native HTTP, then dial only that checked set. A combined deadline bounds
/// DNS plus fallback connects. No environment proxy or DNS re-resolution.
pub(crate) async fn connect_public(host: &str, port: u16) -> Result<TcpStream, String> {
    use crate::fetch::hop_guard::{resolve_permitted, DestinationPolicy};
    if !matches!(port, 25 | 43 | 443) {
        return Err("unsupported public probe port".into());
    }
    let host = host.to_owned();
    tokio::time::timeout(IO_TIMEOUT, async move {
        let addrs = tokio::task::spawn_blocking(move || {
            resolve_permitted(&host, port, DestinationPolicy::default())
        })
        .await
        .map_err(|_| "destination resolution task failed".to_owned())??;
        TcpStream::connect(addrs.as_slice())
            .await
            .map_err(|e| format!("public probe connect failed: {e}"))
    })
    .await
    .map_err(|_| "public probe destination deadline exceeded".to_owned())?
}

/// Opens a TCP connection to `host:port`. With a proxy, it connects to the proxy and asks it for a
/// CONNECT tunnel first. The tunnel is then carried through to the target unchanged.
pub async fn connect_via(
    proxy: Option<(String, u16)>,
    host: &str,
    port: u16,
) -> Result<TcpStream, String> {
    let Some((proxy_host, proxy_port)) = proxy else {
        return connect_public(host, port).await;
    };
    let mut stream = tokio::time::timeout(
        IO_TIMEOUT,
        TcpStream::connect((proxy_host.as_str(), proxy_port)),
    )
    .await
    .map_err(|_| format!("connect to proxy {proxy_host}:{proxy_port} timed out"))?
    .map_err(|e| format!("connect to proxy {proxy_host}:{proxy_port} failed: {e}"))?;

    let request = format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n\r\n");
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|e| format!("CONNECT to proxy failed: {e}"))?;
    // Read the reply head one byte at a time, so no tunnel bytes are consumed.
    let mut head = Vec::new();
    loop {
        let mut byte = [0u8; 1];
        let n = tokio::time::timeout(IO_TIMEOUT, stream.read(&mut byte))
            .await
            .map_err(|_| "proxy CONNECT reply timed out".to_string())?
            .map_err(|e| format!("reading the proxy CONNECT reply failed: {e}"))?;
        if n == 0 {
            return Err("proxy closed the connection before answering CONNECT".to_string());
        }
        head.push(byte[0]);
        if head.ends_with(b"\r\n\r\n") {
            break;
        }
        if head.len() > 8192 {
            return Err("proxy CONNECT reply is too long".to_string());
        }
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    if !connect_reply_ok(&head) {
        let status = head.lines().next().unwrap_or("").to_string();
        return Err(format!("proxy refused CONNECT to {host}:{port}: {status}"));
    }
    Ok(stream)
}

/// One HTTP response: status, headers (names lower-cased), and the decoded body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    /// The first header named `name` (case-insensitive), trimmed.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// `GET https://{host}{path}` with certificate verification. Returns the status code and the
/// body, with chunked transfer decoded. Redirects are not followed.
pub async fn https_get(host: &str, path: &str) -> Result<(u16, Vec<u8>), String> {
    let r = https_request(host, path, "text/plain").await?;
    Ok((r.status, r.body))
}

/// `GET https://{host}{path}` with the given `Accept` header, returning headers as well as the
/// body. Certificate verification and the body limit are the same as [`https_get`].
pub async fn https_request(host: &str, path: &str, accept: &str) -> Result<HttpResponse, String> {
    let config = verified_config()?;
    let name = ServerName::try_from(host.to_string())
        .map_err(|e| format!("invalid host {host:?}: {e}"))?;
    let tcp = connect_via(https_proxy_from_env(), host, 443).await?;
    let connector = tokio_rustls::TlsConnector::from(config);
    let mut tls = tokio::time::timeout(IO_TIMEOUT, connector.connect(name, tcp))
        .await
        .map_err(|_| format!("TLS handshake with {host} timed out"))?
        .map_err(|e| format!("TLS handshake with {host} failed: {e}"))?;

    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: webfold-dns-audit\r\nAccept: {accept}\r\nConnection: close\r\n\r\n"
    );
    tls.write_all(request.as_bytes())
        .await
        .map_err(|e| format!("write to {host} failed: {e}"))?;

    let mut raw = Vec::new();
    let read = tokio::time::timeout(
        IO_TIMEOUT,
        (&mut tls)
            .take(MAX_BODY_BYTES + 16 * 1024)
            .read_to_end(&mut raw),
    )
    .await
    .map_err(|_| format!("reading from {host} timed out"))?;
    match read {
        Ok(_) => {}
        // Many servers close without a TLS close_notify. The bytes read so far are still the
        // whole response, because the request asked for Connection: close.
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {}
        Err(e) => return Err(format!("reading from {host} failed: {e}")),
    }
    parse_http_response_full(&raw)
}

/// Splits a raw HTTP/1.1 response into its status code and body.
pub fn parse_http_response(raw: &[u8]) -> Result<(u16, Vec<u8>), String> {
    let r = parse_http_response_full(raw)?;
    Ok((r.status, r.body))
}

/// Splits a raw HTTP/1.1 response into its status, headers and decoded body.
pub fn parse_http_response_full(raw: &[u8]) -> Result<HttpResponse, String> {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("HTTP response has no header terminator")?;
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let body = &raw[split + 4..];

    let status: u16 = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or("HTTP status line is malformed")?;

    let chunked = head.lines().any(|line| {
        let lower = line.to_ascii_lowercase();
        lower.starts_with("transfer-encoding:") && lower.contains("chunked")
    });
    let body = if chunked {
        dechunk(body)?
    } else {
        body.to_vec()
    };
    if body.len() as u64 > MAX_BODY_BYTES {
        return Err(format!("HTTP body exceeds {MAX_BODY_BYTES} bytes"));
    }
    let headers = head
        .lines()
        .skip(1)
        .filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            Some((name.trim().to_ascii_lowercase(), value.trim().to_string()))
        })
        .collect();
    Ok(HttpResponse {
        status,
        headers,
        body,
    })
}

/// Decodes a `Transfer-Encoding: chunked` body (RFC 9112 §7.1). Chunk extensions are ignored.
pub fn dechunk(mut body: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let line_end = body
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or("chunk size line is not terminated")?;
        let size_text = String::from_utf8_lossy(&body[..line_end]).into_owned();
        let size_hex = size_text.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16)
            .map_err(|_| format!("chunk size {size_hex:?} is not hexadecimal"))?;
        body = &body[line_end + 2..];
        if size == 0 {
            return Ok(out);
        }
        if body.len() < size + 2 {
            return Err("chunk is truncated".to_string());
        }
        out.extend_from_slice(&body[..size]);
        body = &body[size + 2..];
        if out.len() as u64 > MAX_BODY_BYTES {
            return Err(format!("chunked body exceeds {MAX_BODY_BYTES} bytes"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_http_response_reads_status_and_plain_body() {
        let (status, body) = parse_http_response(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n\r\nversion: STSv1\r\n",
        )
        .unwrap();
        assert_eq!(status, 200);
        assert_eq!(body, b"version: STSv1\r\n");
    }

    #[test]
    fn parse_http_response_decodes_chunked_bodies() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6;ext=1\r\n world\r\n0\r\n\r\n";
        let (status, body) = parse_http_response(raw).unwrap();
        assert_eq!(status, 200);
        assert_eq!(body, b"hello world");
    }

    #[test]
    fn dechunk_rejects_truncated_and_non_hex_sizes() {
        assert!(dechunk(b"9\r\nshort\r\n0\r\n\r\n").is_err());
        assert!(dechunk(b"zz\r\nabc\r\n0\r\n\r\n").is_err());
    }

    #[test]
    fn parse_http_response_full_keeps_headers_for_retry_after() {
        let raw = b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 7\r\nContent-Type: application/rdap+json\r\n\r\n{}";
        let r = parse_http_response_full(raw).unwrap();
        assert_eq!(r.status, 429);
        assert_eq!(r.header("retry-after"), Some("7"));
        assert_eq!(r.header("Content-Type"), Some("application/rdap+json"));
        assert_eq!(r.body, b"{}");
    }

    #[test]
    fn proxy_urls_are_parsed_with_or_without_scheme_and_default_port() {
        assert_eq!(
            parse_proxy("http://127.0.0.1:43905"),
            Some(("127.0.0.1".to_string(), 43905))
        );
        assert_eq!(
            parse_proxy("proxy.corp.test:3128/"),
            Some(("proxy.corp.test".to_string(), 3128))
        );
        assert_eq!(
            parse_proxy("http://proxy.corp.test"),
            Some(("proxy.corp.test".to_string(), 80))
        );
        assert_eq!(parse_proxy(""), None);
        assert_eq!(parse_proxy("http://host:notaport"), None);
    }

    #[test]
    fn connect_reply_is_ok_only_for_200() {
        assert!(connect_reply_ok(
            "HTTP/1.1 200 Connection established\r\n\r\n"
        ));
        assert!(!connect_reply_ok("HTTP/1.1 403 Forbidden\r\n\r\n"));
        assert!(!connect_reply_ok(""));
    }

    /// A fake proxy that reads one CONNECT request, checks it, and answers with `reply`.
    async fn fake_proxy(reply: &'static str) -> (u16, tokio::task::JoinHandle<String>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut seen = Vec::new();
            loop {
                let mut byte = [0u8; 1];
                if sock.read(&mut byte).await.unwrap() == 0 {
                    break;
                }
                seen.push(byte[0]);
                if seen.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            sock.write_all(reply.as_bytes()).await.unwrap();
            String::from_utf8_lossy(&seen).into_owned()
        });
        (port, handle)
    }

    #[tokio::test]
    async fn connect_via_asks_the_proxy_for_a_tunnel_to_the_target() {
        let (port, seen) = fake_proxy("HTTP/1.1 200 Connection established\r\n\r\n").await;
        let proxy = Some(("127.0.0.1".to_string(), port));
        let tunnel = connect_via(proxy, "rdap.org", 443).await;
        assert!(tunnel.is_ok(), "got {:?}", tunnel.err());
        let request = seen.await.unwrap();
        assert!(
            request.starts_with("CONNECT rdap.org:443 HTTP/1.1\r\n"),
            "got {request:?}"
        );
    }

    #[tokio::test]
    async fn connect_via_reports_a_refused_tunnel_with_the_proxy_status() {
        let (port, _seen) = fake_proxy("HTTP/1.1 403 Forbidden\r\n\r\n").await;
        let err = connect_via(Some(("127.0.0.1".to_string(), port)), "rdap.org", 443)
            .await
            .expect_err("a 403 must fail");
        assert!(err.contains("403"), "got {err}");
    }

    #[test]
    fn parse_http_response_rejects_a_missing_header_terminator() {
        assert!(parse_http_response(b"HTTP/1.1 200 OK\r\nServer: x\r\n").is_err());
    }

    #[test]
    fn verified_config_builds_from_the_system_store_or_reports_why_not() {
        // Either a usable config, or an explicit reason. Never a panic.
        match verified_config() {
            Ok(_) => {}
            Err(reason) => assert!(!reason.is_empty()),
        }
    }
}

#[cfg(test)]
mod public_probe_tests {
    use super::*;
    #[tokio::test]
    async fn nonpublic_addresses_and_unapproved_ports_are_refused_before_dial() {
        for host in [
            "127.0.0.1",
            "::1",
            "169.254.169.254",
            "10.0.0.1",
            "192.168.1.1",
            "100.64.0.1",
        ] {
            let error = connect_public(host, 443).await.unwrap_err();
            assert!(
                !error.contains("public probe connect failed"),
                "{host}: {error}"
            );
        }
        assert_eq!(
            connect_public("1.1.1.1", 22).await.unwrap_err(),
            "unsupported public probe port"
        );
    }
}
