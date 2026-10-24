//! L3 acquisition wiring — calls `webfold`'s public fetch path (`SPEC.md` §3.4,
//! PLAN.md M0.2). `webfold-view` does not reimplement fetch; it calls
//! `crate::fetch::native::NativeFetcher`. The view engine is a module of `webfold` itself,
//! so there is no external pin to check.

use crate::fetch::native::NativeFetcher;
use crate::{FetchBackend, FetchOptions};

/// Errors from L3 acquisition.
#[derive(Debug)]
pub enum AcquireError {
    /// The underlying `webfold` fetch failed (network error, timeout, non-2xx is
    /// still a successful fetch at this layer — status is reported, not treated as
    /// an error here).
    Fetch(String),
}

impl std::fmt::Display for AcquireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Fetch(e) => write!(f, "webfold fetch failed: {e}"),
        }
    }
}

impl std::error::Error for AcquireError {}

/// A document acquired over the network, before conversion (M0.3).
pub struct Acquired {
    pub url: String,
    pub status: u16,
    pub body: Vec<u8>,
}

/// Acquire `url` through `webfold`'s native fetch backend.
///
/// No stealth header set, no rate limiting (`FetchOptions::rate_limit_ms` default
/// 0 — robots.txt is not consulted, matching `NativeFetcher::fetch_inner`'s
/// behavior when the rate limit is unset). `webfold-view` does not add acquisition
/// policy beyond what `webfold` already exposes (`SPEC.md` §2.3).
pub async fn acquire(url: &str) -> Result<Acquired, AcquireError> {
    let fetcher = NativeFetcher::new();
    let options = FetchOptions {
        follow_redirects: true,
        max_redirects: 5,
        timeout_ms: 10_000,
        ..Default::default()
    };
    let response = fetcher
        .fetch(url, &options)
        .await
        .map_err(AcquireError::Fetch)?;
    Ok(Acquired {
        url: url.to_string(),
        status: response.status,
        body: response.body,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal HTTP/1.1 responder over a loopback `TcpListener` — zero new deps,
    /// per M0.2's task guidance. Serves exactly one request, then the accept thread
    /// exits; good enough for one `acquire()` call per test.
    fn spawn_loopback_http_server(body: &'static str) -> std::net::SocketAddr {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
        let addr = listener.local_addr().expect("read loopback addr");

        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                // Drain the request until end-of-headers before responding: closing a
                // socket with unread bytes still in its receive buffer sends a TCP RST
                // instead of a clean FIN, which the client sees as a connection reset
                // rather than a completed response.
                let mut request = Vec::new();
                let mut chunk = [0u8; 512];
                loop {
                    match stream.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => {
                            request.extend_from_slice(&chunk[..n]);
                            if request.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
                let _ = stream.shutdown(std::net::Shutdown::Write);
            }
        });

        addr
    }

    #[tokio::test]
    async fn acquire_fetches_a_document_from_a_local_http_server() {
        let body = "<html><body>loopback acquisition ok</body></html>";
        let addr = spawn_loopback_http_server(body);
        let url = format!("http://{addr}/");

        // webfold refuses loopback destinations unless the process opts in (SSRF policy); this fixture is the
        // in-process loopback server that opt-in exists for, as in webfold's own tests.
        crate::fetch::hop_guard::set_destination_policy(
            crate::fetch::hop_guard::DestinationPolicy { loopback: true },
        );
        let acquired = acquire(&url).await.expect("acquire over loopback");

        assert_eq!(acquired.status, 200);
        assert_eq!(acquired.url, url);
        assert!(
            String::from_utf8_lossy(&acquired.body).contains("loopback acquisition ok"),
            "expected fetched body to round-trip through webfold's NativeFetcher"
        );
    }

    #[tokio::test]
    async fn acquire_reports_connection_failure_as_an_error() {
        // Port 0 never accepts; nothing is listening on 127.0.0.1:1 in this
        // sandbox either, giving a real (not mocked) connection failure.
        let result = acquire("http://127.0.0.1:1/").await;
        assert!(result.is_err(), "a refused connection must surface as Err");
    }
}
