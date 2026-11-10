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

/// Response bodies larger than this are truncated. An MTA-STS policy is a few hundred bytes.
const MAX_BODY_BYTES: u64 = 64 * 1024;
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

/// `GET https://{host}{path}` with certificate verification. Returns the status code and the
/// body, with chunked transfer decoded. Redirects are not followed.
pub async fn https_get(host: &str, path: &str) -> Result<(u16, Vec<u8>), String> {
    let config = verified_config()?;
    let name = ServerName::try_from(host.to_string())
        .map_err(|e| format!("invalid host {host:?}: {e}"))?;
    let tcp = tokio::time::timeout(IO_TIMEOUT, TcpStream::connect((host, 443)))
        .await
        .map_err(|_| format!("connect to {host}:443 timed out"))?
        .map_err(|e| format!("connect to {host}:443 failed: {e}"))?;
    let connector = tokio_rustls::TlsConnector::from(config);
    let mut tls = tokio::time::timeout(IO_TIMEOUT, connector.connect(name, tcp))
        .await
        .map_err(|_| format!("TLS handshake with {host} timed out"))?
        .map_err(|e| format!("TLS handshake with {host} failed: {e}"))?;

    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: webfold-dns-audit\r\nAccept: text/plain\r\nConnection: close\r\n\r\n"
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
    parse_http_response(&raw)
}

/// Splits a raw HTTP/1.1 response into its status code and body.
pub fn parse_http_response(raw: &[u8]) -> Result<(u16, Vec<u8>), String> {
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
    Ok((status, body))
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
