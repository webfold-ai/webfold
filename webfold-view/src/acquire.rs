//! L3 acquisition wiring — calls `webfold`'s public fetch path (`SPEC.md` §3.4,
//! PLAN.md M0.2). `webfold-view` does not reimplement fetch; it calls
//! `webfold::fetch::native::NativeFetcher`, an external crate at a pinned revision
//! (`AGENTS.md` §8).

use webfold::fetch::native::NativeFetcher;
use webfold::{FetchBackend, FetchOptions};

/// The `webfold` git revision this crate is pinned to (mirrors `Cargo.toml`'s
/// `rev = "..."` for the `webfold` dependency). Kept as a source-level constant, not
/// only in `Cargo.toml`, so [`check_pinned_rev`] can catch pin drift — `Cargo.lock`
/// updated without this constant following — as a real test failure rather than a
/// silent divergence between what the manifest says and what the lockfile resolved.
pub const WEBFOLD_PINNED_REV: &str = "8b164d61ada2642aceac9df5d937fc8c2eb87502";

/// Errors from L3 acquisition.
#[derive(Debug)]
pub enum AcquireError {
    /// The underlying `webfold` fetch failed (network error, timeout, non-2xx is
    /// still a successful fetch at this layer — status is reported, not treated as
    /// an error here).
    Fetch(String),
    /// The locked `webfold` revision does not match [`WEBFOLD_PINNED_REV`].
    PinMismatch {
        locked: String,
        expected: &'static str,
    },
}

impl std::fmt::Display for AcquireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Fetch(e) => write!(f, "webfold fetch failed: {e}"),
            Self::PinMismatch { locked, expected } => write!(
                f,
                "webfold pin mismatch: Cargo.lock resolved {locked}, webfold-view is pinned to {expected}"
            ),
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

/// Extract the `webfold` package's resolved git revision from a `Cargo.lock`'s text.
///
/// `Cargo.lock`'s git source entries look like
/// `source = "git+https://github.com/Ptyktos/webfold?rev=<short>#<full-40-hex>"`; the
/// full revision after `#` is what actually got built, independent of how short a
/// rev the manifest wrote. Returns `None` if `webfold` is not present as a package
/// in `lockfile` (a lockfile with no such entry is not a mismatch, it is missing
/// data — callers must not treat `None` as "matches").
pub fn locked_webfold_rev(lockfile: &str) -> Option<String> {
    let mut in_webfold_package = false;
    for line in lockfile.lines() {
        let line = line.trim();
        if line == "[[package]]" {
            in_webfold_package = false;
            continue;
        }
        if line == "name = \"webfold\"" {
            in_webfold_package = true;
            continue;
        }
        if in_webfold_package {
            if let Some(rest) = line.strip_prefix("source = ") {
                let rest = rest.trim_matches('"');
                return rest.rsplit('#').next().map(str::to_string);
            }
        }
    }
    None
}

/// Validate a resolved `webfold` revision against [`WEBFOLD_PINNED_REV`].
///
/// A real, non-vacuous check: `webfold-view`'s L3 acquisition wiring was written
/// and tested against one exact `webfold` revision (`AGENTS.md` §8's pin
/// discipline). Any other resolved revision — even a byte-identical fork commit
/// with a different hash — MUST be rejected rather than silently trusted.
pub fn check_pinned_rev(locked_rev: &str) -> Result<(), AcquireError> {
    if locked_rev != WEBFOLD_PINNED_REV {
        return Err(AcquireError::PinMismatch {
            locked: locked_rev.to_string(),
            expected: WEBFOLD_PINNED_REV,
        });
    }
    Ok(())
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

    #[test]
    fn locked_webfold_rev_parses_a_git_source_line() {
        let lockfile = r#"
[[package]]
name = "webfold"
version = "0.1.0"
source = "git+https://github.com/Ptyktos/webfold?rev=8b164d6#8b164d61ada2642aceac9df5d937fc8c2eb87502"

[[package]]
name = "other"
version = "0.1.0"
"#;
        assert_eq!(
            locked_webfold_rev(lockfile).as_deref(),
            Some("8b164d61ada2642aceac9df5d937fc8c2eb87502")
        );
    }

    #[test]
    fn locked_webfold_rev_is_none_when_webfold_is_absent() {
        let lockfile = "[[package]]\nname = \"other\"\nversion = \"0.1.0\"\n";
        assert_eq!(locked_webfold_rev(lockfile), None);
    }

    #[test]
    fn pinned_rev_matches_this_crates_own_cargo_lock() {
        let lockfile = include_str!("../Cargo.lock");
        let locked = locked_webfold_rev(lockfile).expect("webfold present in Cargo.lock");
        check_pinned_rev(&locked).expect("Cargo.lock's resolved webfold rev must match the pin");
    }

    #[test]
    fn check_pinned_rev_rejects_a_known_bad_revision() {
        let known_bad = "0000000000000000000000000000000000dead";
        let err = check_pinned_rev(known_bad).expect_err("a wrong revision must be rejected");
        match err {
            AcquireError::PinMismatch { locked, expected } => {
                assert_eq!(locked, known_bad);
                assert_eq!(expected, WEBFOLD_PINNED_REV);
            }
            other => panic!("expected PinMismatch, got {other:?}"),
        }
    }
}
